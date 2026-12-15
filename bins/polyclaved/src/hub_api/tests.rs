use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use polyclave_core::{mirror::MirrorManager, runner::RunnerConfig};
use polyclave_hub::provider::{FunctionCall, HubReply, ToolCall};
use std::sync::atomic::AtomicUsize;
use tower::ServiceExt;

#[cfg(unix)]
#[tokio::test]
async fn non_dsh_hub_turn_reads_branch_commits_file_and_ci() {
    non_dsh_branch_fixture(true).await;
}

#[cfg(unix)]
#[tokio::test]
async fn non_dsh_hub_turn_reads_local_branch_without_github() {
    non_dsh_branch_fixture(false).await;
}

#[cfg(unix)]
async fn non_dsh_branch_fixture(with_github: bool) {
    use polyclave_hub::cli_provider::{CliHubProvider, SupervisedCli};
    use std::future::IntoFuture;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicBool;

    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    git_cmd(&repo, &["add", "hello.txt"]);
    git_cmd(&repo, &["commit", "-m", "base"]);
    git_cmd(&repo, &["checkout", "-b", "dot/test"]);
    std::fs::write(repo.join("branch.txt"), "branch only\n").unwrap();
    git_cmd(&repo, &["add", "branch.txt"]);
    git_cmd(&repo, &["commit", "-m", "branch change"]);
    let sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    git_cmd(&repo, &["checkout", "main"]);
    assert!(!repo.join("branch.txt").exists());
    assert_eq!(
        git_cmd(&repo, &["show", "dot/test:branch.txt"]),
        "branch only"
    );
    if with_github {
        git_cmd(
            &repo,
            &["remote", "add", "origin", "https://github.com/o/r.git"],
        );
    }

    async fn github(
        axum::extract::State(sha): axum::extract::State<String>,
        uri: axum::http::Uri,
    ) -> (StatusCode, axum::Json<Value>) {
        let value = match uri.path() {
            "/repos/o/r/branches" => json!([{"name":"dot/test","commit":{"sha":sha}}]),
            "/repos/o/r" => json!({"default_branch":"main"}),
            "/repos/o/r/compare/main...dot/test" => {
                json!({"commits":[{"sha":sha,"commit":{"message":"branch change","author":{"name":"Fixture"}}}],"files":[]})
            }
            "/repos/o/r/branches/dot/test" => {
                json!({"commit":{"sha":sha,"commit":{"tree":{"sha":"def"}}}})
            }
            "/repos/o/r/git/trees/def" => {
                json!({"truncated":false,"tree":[{"path":"branch.txt","mode":"100644","type":"blob","sha":"abc"}]})
            }
            "/repos/o/r/contents/branch.txt" if uri.query() == Some(&format!("ref={sha}")) => {
                json!({"type":"file","encoding":"base64","size":12,"content":"YnJhbmNoIG9ubHkK"})
            }
            "/repos/o/r/actions/runs"
                if uri.query() == Some(&format!("head_sha={sha}&per_page=10")) =>
            {
                json!({"total_count":1,"workflow_runs":[{"id":1,"head_sha":sha}]})
            }
            "/repos/o/r/actions/runs/1/jobs" => {
                json!({"total_count":1,"jobs":[{"id":2,"name":"build","conclusion":"success"}]})
            }
            _ => {
                return (
                    StatusCode::NOT_FOUND,
                    axum::Json(json!({"message":"missing"})),
                )
            }
        };
        (StatusCode::OK, axum::Json(value))
    }
    let github_server = if with_github {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(
            axum::serve(
                listener,
                Router::new()
                    .fallback(axum::routing::get(github))
                    .with_state(sha.clone()),
            )
            .into_future(),
        );
        hub.set_scm(Arc::new(
            GitHubScmClient::new(
                GitHubConfig::new(SecretToken::new("fixture-token"), None)
                    .with_base_urls(&base, &base),
            )
            .unwrap(),
        ));
        Some(server)
    } else {
        None
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mcp_url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let mcp_server = tokio::spawn(
        axum::serve(
            listener,
            Router::new()
                .route("/mcp", axum::routing::post(super::http::mcp))
                .with_state(hub.clone()),
        )
        .into_future(),
    );

    // The fake Claude reads the actual generated MCP config and calls the real Hub endpoint.
    let cli = dir.path().join("fake-claude");
    std::fs::write(&cli, r##"#!/usr/bin/env python3
import json, sys, urllib.request
args = sys.argv[1:]
config = json.load(open(args[args.index('--mcp-config') + 1]))['mcpServers']['host']
allowed = args[args.index('--allowedTools') + 1].split(',')
sys.stdin.read()
answers = {}
for i, (name, arguments) in enumerate([
    ('list_branches', {'prefix':'dot/'}),
    ('branch_commits', {'branch':'dot/test'}),
    ('read_branch_file', {'branch':'dot/test','path':'branch.txt'}),
    ('branch_ci_runs', {'branch':'dot/test'})
]):
    assert 'mcp__host__' + name in allowed
    data = json.dumps({'jsonrpc':'2.0','id':i+1,'method':'tools/call','params':{'name':name,'arguments':arguments}}).encode()
    request = urllib.request.Request(config['url'], data=data, headers={**config['headers'], 'Content-Type':'application/json'})
    result = json.load(urllib.request.urlopen(request))['result']
    assert result['isError'] is False, result
    answers[name] = json.loads(result['content'][0]['text'])
print(json.dumps({'type':'system','subtype':'init','session_id':'fixture'}), flush=True)
print(json.dumps({'type':'assistant','message':{'content':[{'type':'text','text':json.dumps(answers)}]}}), flush=True)
print(json.dumps({'type':'result','is_error':False}), flush=True)
"##).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    for name in ["scratch", "home", "tmp"] {
        std::fs::create_dir_all(dir.path().join(name)).unwrap();
    }
    hub.store.write(|db| { db.execute("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('claude-fixture','Claude','claude_cli','[]','now')", [])?; db.execute("UPDATE sessions SET profile_id='claude-fixture', provider_model='default' WHERE id='hub'", [])?; Ok(()) }).unwrap();
    hub.store
        .hub_enqueue("hub", "branch-read", "read the branch")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "polyclaved",
            "--bin",
            "polyclaved",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let supervisor = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|v| {
            (v["reason"] == "compiler-artifact" && v["target"]["name"] == "polyclaved")
                .then(|| v["executable"].as_str().map(PathBuf::from))
                .flatten()
        })
        .unwrap();
    let provider = CliHubProvider::new(
        hub.store.clone(),
        Arc::new(SupervisedCli {
            store: hub.store.clone(),
            vendor: Vendor::Claude,
            supervisor,
            executable: cli,
            home: dir.path().join("home"),
            scratch: dir.path().join("scratch"),
            tmp: dir.path().join("tmp"),
            mcp_url,
            manager: false,
            stop: Arc::new(AtomicBool::new(false)),
        }),
    );
    let (tx, _) = broadcast::channel(16);
    let reply = tokio::task::spawn_blocking(move || provider.reply(claim, "system", &[], tx))
        .await
        .unwrap()
        .unwrap();
    let answers: Value = serde_json::from_str(&reply.text).unwrap();
    assert_eq!(answers["list_branches"]["branches"][0]["name"], "dot/test");
    assert_eq!(answers["list_branches"]["branches"][0]["sha"], sha);
    assert_eq!(answers["branch_commits"]["commits"][0]["sha"], sha);
    assert_eq!(answers["read_branch_file"]["content"], "branch only\n");
    for name in ["list_branches", "branch_commits", "read_branch_file"] {
        assert_eq!(answers[name]["source"], "local");
    }
    assert!(answers["list_branches"]["branches"][0]["commit_time"].is_string());
    assert!(answers["branch_commits"]["commit_time"].is_string());
    assert!(answers["read_branch_file"]["commit_time"].is_string());
    if with_github {
        assert_eq!(answers["branch_ci_runs"]["head_sha"], sha);
        assert_eq!(
            answers["branch_ci_runs"]["runs"][0]["jobs"][0]["conclusion"],
            "success"
        );
        assert_eq!(answers["branch_ci_runs"]["source"], "github");
    } else {
        assert_eq!(
            answers["branch_ci_runs"]["message"],
            "no CI for this project; see the host verification of the Run"
        );
    }
    mcp_server.abort();
    if let Some(server) = github_server {
        server.abort();
    }
    hub.close().await;
}

#[tokio::test]
async fn readonly_branch_tools_explain_unconfigured_github() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let caller = ToolScope::new(1, "hub", "hub", repo.to_str().unwrap());
    for name in [
        "list_branches",
        "branch_commits",
        "read_branch_file",
        "branch_ci_runs",
    ] {
        assert!(hub
            .call_tool(&caller, name, json!({}))
            .await
            .unwrap_err()
            .to_string()
            .contains("GitHub not connected"));
    }
    hub.close().await;
}

#[tokio::test]
async fn get_run_refuses_missing_run_id_and_other_project_runs() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let other_repo = dir.path().join("other-repo");
    std::fs::create_dir_all(&other_repo).unwrap();
    let other_repo_str = polyclave_os::canonical_real_path(&other_repo)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    hub.store
        .write({
            let other_repo_str = other_repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub-other','Other Hub','hub',?1,'api','m1','now'),
                           ('w-other','Other Worker','worker',?1,'api','m1','now')",
                    [&other_repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t-other','hub-other',?1,'Other','{}','explicit_user',1,1,'active','now','now')",
                    [&other_repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('r-other','t-other','hub-other','w-other','req-other',?1,'codex','review','/m','main','base','done','now','now')",
                    [&other_repo_str],
                )?;
                Ok(())
            }
        })
        .unwrap();

    let caller = ToolScope::new(1, "hub", "hub", repo.to_str().unwrap());
    for bad in [json!({}), json!({"run_id": ""}), json!({"run_id": "   "})] {
        assert!(
            hub.call_tool(&caller, "get_run", bad.clone())
                .await
                .unwrap_err()
                .to_string()
                .contains("run_id is required"),
            "{bad}"
        );
    }
    assert!(hub
        .call_tool(&caller, "get_run", json!({"run_id": "r-missing"}))
        .await
        .unwrap_err()
        .to_string()
        .contains("run not found"));
    assert!(hub
        .call_tool(&caller, "get_run", json!({"run_id": "r-other"}))
        .await
        .unwrap_err()
        .to_string()
        .contains("different repository"));
    assert!(hub
        .call_tool(
            &caller,
            "get_run",
            json!({"run_id": "r-other", "repo_cwd": other_repo_str}),
        )
        .await
        .is_err());

    hub.close().await;
}

#[tokio::test]
async fn get_run_no_report_semantics_tool_description_and_blocking_execution() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    hub.store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-norm','W Norm','worker',?1,'api','m1','now'),
                           ('w-rev-none','W Rev','worker',?1,'api','m1','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t1','hub',?1,'T','{}','explicit_user',2,2,'active','now','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,review_only,status,created_at,updated_at)
                     VALUES('r-norm-none','t1','hub','w-norm','req-nn',?1,'codex','do work','/m','main','base',0,'done','now','now'),
                           ('r-rev-none','t1','hub','w-rev-none','req-rn',?1,'codex','review only','/m','main','base',1,'interrupted','now','now')",
                    [&repo_str],
                )?;
                Ok(())
            }
        })
        .unwrap();

    for is_hub in [true, false] {
        let tools = tool_list(is_hub);
        let get_run_tool = tools.iter().find(|t| t["name"] == "get_run").unwrap();
        let desc = get_run_tool["description"].as_str().unwrap();
        assert!(desc.contains("report_present"), "{desc}");
        assert!(desc.contains("valid_review"), "{desc}");
        assert!(desc.contains("null"), "{desc}");
    }

    let caller = ToolScope::new(1, "hub", "hub", &repo_str);
    // Normal Run with no report: `report_present: false`, `missing_sections: []`, `valid_review: null`.
    let norm = hub
        .call_tool(&caller, "get_run", json!({"run_id": "r-norm-none"}))
        .await
        .unwrap();
    assert_eq!(norm["report_present"], false);
    assert_eq!(norm["missing_sections"], json!([]));
    assert!(norm["valid_review"].is_null(), "{norm}");

    // Review-only Run with no report: `report_present: false`, `missing_sections: []`, `valid_review: false`.
    let rev = hub
        .execute_tool(
            caller.clone(),
            "get_run".into(),
            json!({"run_id": "r-rev-none"}),
            Stop::default(),
        )
        .await
        .unwrap();
    assert_eq!(rev["report_present"], false);
    assert_eq!(rev["missing_sections"], json!([]));
    assert_eq!(rev["valid_review"], false);

    // Concurrent task on the current_thread runtime makes progress while `get_run` runs via `blocking`.
    let (res, ticked) = tokio::join!(
        hub.call_tool(&caller, "get_run", json!({"run_id": "r-norm-none"})),
        async {
            tokio::task::yield_now().await;
            true
        }
    );
    assert!(ticked);
    assert_eq!(res.unwrap()["run_id"], "r-norm-none");

    hub.close().await;
}

#[tokio::test]
async fn local_run_branch_and_mirror_include_exact_host_check() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, sha) = setup_git_run_fixture(dir.path(), &hub);
    let repo = dir.path().join("repo");
    let caller = ToolScope::new(1, "hub", "hub", repo.to_str().unwrap());
    let id = run_id.clone();
    let checked_sha = sha.clone();
    hub.store.write(move |db| {
        db.execute("INSERT INTO test_results(run_id,sha,source,name,check_id,status,summary,recorded_at) VALUES(?1,?2,'host_run','','','passed','host passed','now')", params![id,checked_sha])?;
        Ok(())
    }).unwrap();
    let ci = hub
        .call_tool(
            &caller,
            "branch_ci_runs",
            json!({"branch":format!("polyclave/{run_id}")}),
        )
        .await
        .unwrap();
    assert_eq!(ci["host_check"]["sha"], sha);
    assert_eq!(ci["host_check"]["status"], "passed");
    git_cmd(
        &repo,
        &["branch", "-f", &format!("polyclave/{run_id}"), "main"],
    );
    let changed = hub
        .call_tool(
            &caller,
            "branch_ci_runs",
            json!({"branch":format!("polyclave/{run_id}")}),
        )
        .await
        .unwrap();
    assert!(changed["host_check"].is_null());
    let result = hub
        .call_tool(
            &caller,
            "branch_commits",
            json!({"branch":format!("agent/{run_id}/a1")}),
        )
        .await
        .unwrap();
    assert_eq!(result["source"], "mirror");
    assert_eq!(result["commits"][0]["sha"], sha);
    let result = hub
        .call_tool(
            &caller,
            "read_branch_file",
            json!({"branch":format!("refs/bases/{run_id}"),"path":"src/lib.rs"}),
        )
        .await
        .unwrap();
    assert_eq!(result["source"], "mirror");
    assert_eq!(result["content"], "pub fn v() -> i32 { 1 }\n");
    hub.close().await;
}

#[tokio::test]
async fn readonly_branch_tools_use_project_origin_and_scm_client() {
    async fn fake(uri: axum::http::Uri) -> (StatusCode, axum::Json<Value>) {
        let path = uri.path();
        let value = if path == "/repos/o/r/branches" {
            json!([{"name":"dot/test","commit":{"sha":"abc"}}, {"name":"remote/only","commit":{"sha":"abc"}}])
        } else if path == "/repos/o/r" {
            json!({"default_branch":"main"})
        } else if path == "/repos/o/r/compare/main...dot/test"
            || path == "/repos/o/r/compare/main...remote/only"
        {
            json!({"commits":[{"sha":"abc","commit":{"message":"change","author":{"name":"test"}}}],"files":[]})
        } else if path == "/repos/o/r/contents/file" {
            json!({"type":"file","encoding":"base64","size":2,"content":"aGk="})
        } else if path == "/repos/o/r/branches/dot/test"
            || path == "/repos/o/r/branches/remote/only"
        {
            json!({"commit":{"sha":"abc","commit":{"tree":{"sha":"def"}}}})
        } else if path == "/repos/o/r/git/trees/def" {
            json!({"truncated":false,"tree":[{"path":"file","mode":"100644","type":"blob","sha":"abc"}]})
        } else if path == "/repos/o/r/actions/runs" {
            json!({"total_count":1,"workflow_runs":[{"id":1}]})
        } else if path == "/repos/o/r/actions/runs/1/jobs" {
            json!({"total_count":1,"jobs":[{"id":2,"name":"build","conclusion":"success"}]})
        } else {
            return (
                StatusCode::NOT_FOUND,
                axum::Json(json!({"message":"missing"})),
            );
        };
        (StatusCode::OK, axum::Json(value))
    }
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    git_cmd(&repo, &["add", "hello.txt"]);
    git_cmd(&repo, &["commit", "-m", "base"]);
    git_cmd(&repo, &["checkout", "-b", "dot/test"]);
    std::fs::write(repo.join("file"), "hi").unwrap();
    git_cmd(&repo, &["add", "file"]);
    git_cmd(&repo, &["commit", "-m", "change"]);
    git_cmd(
        &repo,
        &["remote", "add", "origin", "https://github.com/o/r.git"],
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, Router::new().fallback(axum::routing::get(fake)))
            .await
            .unwrap()
    });
    let client = GitHubScmClient::new(
        GitHubConfig::new(SecretToken::new("fixture-token"), None).with_base_urls(&base, &base),
    )
    .unwrap();
    hub.set_scm(Arc::new(client));
    let caller = ToolScope::new(1, "hub", "hub", repo.to_str().unwrap());
    for (name, args, expected) in [
        ("list_branches", json!({"prefix":"dot/"}), "dot/test"),
        ("branch_commits", json!({"branch":"dot/test"}), "change"),
        (
            "read_branch_file",
            json!({"branch":"dot/test","path":"file"}),
            "hi",
        ),
        ("branch_ci_runs", json!({"branch":"dot/test"}), "success"),
    ] {
        let value = hub.call_tool(&caller, name, args).await.unwrap();
        assert_eq!(
            value["source"],
            if name == "branch_ci_runs" {
                "github"
            } else {
                "local"
            }
        );
        let result = value.to_string();
        assert!(result.contains(expected), "{name}: {result}");
    }
    for (name, args) in [
        ("list_branches", json!({"prefix":"remote/"})),
        ("branch_commits", json!({"branch":"remote/only"})),
        (
            "read_branch_file",
            json!({"branch":"remote/only","path":"file"}),
        ),
    ] {
        let value = hub.call_tool(&caller, name, args).await.unwrap();
        assert_eq!(value["source"], "github");
    }
    server.abort();
    hub.close().await;
}

#[tokio::test]
async fn hidden_projects_round_trip_route() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let path = "/api/settings/hidden-projects";
    let one = std::env::temp_dir().join("polyclave-hidden-one");
    let two = std::env::temp_dir().join("polyclave-hidden-two");
    let one = one.to_str().unwrap();
    let two = two.to_str().unwrap();
    let request = |body: Value| {
        Request::put(path)
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let response = app.clone().oneshot(authed_get(path)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&response.into_body().collect().await.unwrap().to_bytes())
            .unwrap(),
        json!([])
    );
    for (body, expected) in [
        (
            json!({"repo_cwd":format!(" {one} "),"hidden":true}),
            json!([one]),
        ),
        (json!({"repo_cwd":two,"hidden":true}), json!([one, two])),
        (json!({"repo_cwd":one,"hidden":false}), json!([two])),
    ] {
        let response = app.clone().oneshot(request(body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<Value>(
                &response.into_body().collect().await.unwrap().to_bytes()
            )
            .unwrap(),
            expected
        );
    }
    hub.close().await;
}

#[tokio::test]
async fn hidden_projects_refuse_paths_that_cannot_match() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    for path in ["", "   ", "relative/repo"] {
        let request = Request::put("/api/settings/hidden-projects")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"repo_cwd":path,"hidden":true}).to_string(),
            ))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["code"], "invalid_request");
        assert_eq!(value["message"], "repo_cwd must be an absolute path");
    }
    for body in [
        json!({"repo_cwd":"/tmp/a","hidden":true,"extra":1}),
        json!({"repo_cwd":"/tmp/a"}),
    ] {
        let request = Request::put("/api/settings/hidden-projects")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
    hub.close().await;
}

#[tokio::test]
async fn hidden_projects_put_succeeds_from_a_desktop_origin() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let path = "/api/settings/hidden-projects";
    let repo_dir = std::env::temp_dir().join("polyclave-hidden-desktop");
    let repo_str = repo_dir.to_str().unwrap();

    let preflight = Request::options(path)
        .header("host", "127.0.0.1:4310")
        .header("origin", "tauri://localhost")
        .header("access-control-request-method", "PUT")
        .header(
            "access-control-request-headers",
            "authorization, content-type",
        )
        .body(Body::empty())
        .unwrap();
    let preflight_resp = app.clone().oneshot(preflight).await.unwrap();
    assert_eq!(preflight_resp.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        preflight_resp
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("tauri://localhost")
    );
    let allow_methods = preflight_resp
        .headers()
        .get("access-control-allow-methods")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(allow_methods.split(',').any(|m| m.trim() == "PUT"));

    let put_req = Request::put(path)
        .header("host", "127.0.0.1:4310")
        .header("origin", "tauri://localhost")
        .header("authorization", "Bearer test-only")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"repo_cwd": repo_str, "hidden": true}).to_string(),
        ))
        .unwrap();
    let put_resp = app.clone().oneshot(put_req).await.unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&put_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body, json!([repo_str]));

    hub.close().await;
}

#[tokio::test]
async fn manual_ticket_close_refuses_missing_and_closed_tickets() {
    let (_dir, hub, _rx) = test_hub().await;
    insert_ticket(&hub.store, "close-me", "hub", "repo", 1, "active");
    insert_ticket(&hub.store, "close-done", "hub", "repo", 1, "active");
    insert_ticket(&hub.store, "close-busy", "hub", "repo", 1, "active");
    hub.store.write(|db| {
        db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('close-worker','worker','worker','repo','api','gpt-5','now')", [])?;
        db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES('close-run','close-busy','hub','close-worker','close-request','repo','codex','work','mirror','main','base','pending','now','now')", [])?;
        Ok(())
    }).unwrap();
    let app = daemon_router(&hub);
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/close-done/close",
            json!({"status":"done"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/close-busy/close",
            json!({"status":"done"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        body["message"],
        "this ticket still has a pending or running run"
    );
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/close-me/close",
            json!({"status":"cancelled"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/close-me/close",
            json!({"status":"done"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["message"], "this ticket is already cancelled");
    let response = app
        .oneshot(authed_post(
            "/api/tickets/missing/close",
            json!({"status":"done"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["message"], "ticket not found");
    hub.close().await;
}

#[tokio::test]
async fn ticket_tool_mcp_reports_missing_title() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "ticket-refusal", "create ticket")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let request = Request::post("/mcp")
        .header("authorization", format!("Bearer {}", claim.turn_credential()))
        .header("content-type", "application/json")
        .body(Body::from(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"create_or_update_ticket","arguments":{}}}).to_string())).unwrap();
    let response = Router::new()
        .route("/mcp", axum::routing::post(super::http::mcp))
        .with_state(hub.clone())
        .oneshot(request)
        .await
        .unwrap();
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["result"]["isError"], true);
    assert_eq!(body["result"]["content"][0]["text"], "title is required");
    hub.close().await;
}

#[tokio::test]
async fn ticket_tool_refusals_explain_invalid_inputs_and_updates() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "ticket-inputs", "create ticket")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    for (args, expected) in [
        (json!({}), "title is required"),
        (json!({"title":"test"}), "mandate is required"),
        (
            json!({"status":"done"}),
            "new tickets must have active status",
        ),
        (
            json!({"ticket_id":"missing"}),
            "ticket not found in this session",
        ),
    ] {
        assert_eq!(
            hub.call_tool(&scope, "create_or_update_ticket", args)
                .await
                .unwrap_err()
                .to_string(),
            expected
        );
    }
    insert_ticket(
        &hub.store,
        "update-refusal",
        "hub",
        &claim.repo,
        1,
        "active",
    );
    for (args, expected) in [
        (
            json!({"ticket_id":"update-refusal", "title":""}),
            "ticket title must be non-empty and at most 256 bytes",
        ),
        (
            json!({"ticket_id":"update-refusal", "max_runs":2}),
            "ticket budget cannot be increased by this tool",
        ),
        (
            json!({"ticket_id":"update-refusal", "status":"proposed"}),
            "cannot change ticket status from active to proposed",
        ),
        (
            json!({"ticket_id":"update-refusal", "message_id":999}),
            "ticket message cannot be changed",
        ),
        (
            json!({"ticket_id":"update-refusal", "mandate":{"goal":"x","allowed_paths":["a"],"forbidden_actions":[],"acceptance_criteria":[]}}),
            "ticket mandate cannot be changed",
        ),
    ] {
        assert_eq!(
            hub.call_tool(&scope, "create_or_update_ticket", args)
                .await
                .unwrap_err()
                .to_string(),
            expected
        );
    }
    hub.close().await;
}

#[tokio::test]
async fn async_gate_failure_persists_sanitized_notice_and_detail() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    let state = Arc::new(MockScmState::default());
    *state.open_error.lock().unwrap() = Some("upstream-secret-canary".into());
    hub.set_scm(Arc::new(MockScmClient {
        state,
        polled: None,
    }));
    hub.set_pusher(Arc::new(MockPusher::new()));
    hub.store.hub_enqueue("hub", "gate-canary", "gate").unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let gate = hub.call_tool(&scope, "run_pr_gate", json!({"run_id":run_id,"repo_slug":"org/repo","branch":"feat/canary","pr_title":"Canary"})).await.unwrap();
    let gate_id = gate["id"].as_str().unwrap();
    hub.wait_pr_gate(gate_id).await;
    let gate = hub.store.pr_gate(gate_id).unwrap();
    assert_eq!(gate.status, polyclave_proto::PrGateStatus::Failed);
    let detail = gate.status_detail.unwrap();
    assert!(!detail.contains("upstream-secret-canary"));
    let notice = hub
        .store
        .hub_messages("hub")
        .unwrap()
        .into_iter()
        .find(|m| m.text.contains(&format!("PR gate {gate_id} failed:")))
        .unwrap();
    assert!(!notice.text.contains("upstream-secret-canary"));
    assert!(notice.text.contains(&detail));
    hub.close().await;
}

#[tokio::test]
#[cfg(unix)]
async fn cli_model_discovery_routes_use_fixtures_and_user_patch() {
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os("POLYCLAVE_DISCOVERY_CHILD").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let patch = dir
            .path()
            .join("profiles")
            .join("headless")
            .join("cordis.patch.yml");
        std::fs::create_dir_all(patch.parent().unwrap()).unwrap();
        std::fs::write(&patch, "fixture").unwrap();
        for (name, script) in [
            ("agy", "#!/bin/sh\nprintf 'agy-model\\tAgy model\\n'\n"),
            ("dsh", "#!/bin/sh\n[ \"$1\" = --profile ] && [ \"$2\" = headless ] && [ \"$3\" = --patch ] && [ \"$4\" = \"$DSH_HOME/profiles/headless/cordis.patch.yml\" ] && [ \"$5\" = --dump-config ] || exit 1\nprintf '%s\\n' '- id: agent-default-model' '  config:' '    provider: alpha' '    model: first' '- id: providers' '    providers:' '      alpha:' '        models:' '          - id: first' '      beta:' '        models:' '          - id: second'\n"),
        ] {
            let path = bin.join(name);
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hub_api::tests::cli_model_discovery_routes_use_fixtures_and_user_patch",
                "--nocapture",
            ])
            .env("POLYCLAVE_DISCOVERY_CHILD", "1")
            .env(
                "PATH",
                std::env::join_paths([
                    bin.as_path(),
                    std::path::Path::new("/usr/bin"),
                    std::path::Path::new("/bin"),
                ])
                .unwrap(),
            )
            .env("DSH_HOME", dir.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let (_dir, hub, _rx) = test_hub().await;
    hub.store.builtin_profiles().unwrap();
    let app = daemon_router(&hub);
    let response = app
        .clone()
        .oneshot(authed_get("/api/profiles"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let profiles: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    for (id, model) in [("agy-cli", "agy-model"), ("dsh-cli", "beta/second")] {
        let profile = profiles
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap();
        assert!(profile["models"]
            .as_array()
            .unwrap()
            .contains(&json!(model)));
        let response = app
            .clone()
            .oneshot(authed_post(
                "/api/sessions/hub/profile",
                json!({"profile_id":id,"model":model}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response = app
            .clone()
            .oneshot(authed_post(
                "/api/sessions/hub/profile",
                json!({"profile_id":id,"model":"not-offered"}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(body["message"].as_str().unwrap().contains("not offered"));
    }
    let selected: String = hub
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT provider_model FROM sessions WHERE id='hub'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(selected, "beta/second");
    let overlay = polyclave_adapters::render_dsh_patch_yaml(None, Some(&selected)).unwrap();
    assert!(overlay.contains("    provider: beta\n"));
    assert!(overlay.contains("    model: \"second\"\n"));
    hub.close().await;
}

#[tokio::test]
async fn missing_gate_run_has_specific_http_reason() {
    let (_dir, hub, _rx) = test_hub().await;
    let response = daemon_router(&hub)
        .oneshot(authed_post("/api/pr-gates/missing/run", json!({})))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["message"], "run not found");
    hub.close().await;
}

#[tokio::test]
async fn profile_switch_http_explains_refusals() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE provider_profiles SET models_json='[\"a\",\"b\"]' WHERE id='api'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let app = daemon_router(&hub);
    for (profile, model, code, message) in [
        ("missing", "a", StatusCode::NOT_FOUND, "profile not found"),
        (
            "api",
            "z",
            StatusCode::CONFLICT,
            "model z is not offered by profile api; choose one of: a, b",
        ),
    ] {
        let response = app
            .clone()
            .oneshot(authed_post(
                "/api/sessions/hub/profile",
                json!({"profile_id":profile,"model":model}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), code);
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["message"], message);
    }
    hub.store
        .hub_enqueue("hub", "profile-busy", "request")
        .unwrap();
    hub.store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    let response = app
        .oneshot(authed_post(
            "/api/sessions/hub/profile",
            json!({"profile_id":"api","model":"a"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        body["message"],
        "stop the Hub turn before switching profile"
    );
    hub.close().await;
}

#[tokio::test]
async fn local_cli_can_extend_and_close_but_remote_device_cannot() {
    let (_dir, hub, _rx) = test_hub().await;
    insert_ticket(&hub.store, "local-ticket", "hub", "repo", 1, "active");
    let (_, local) = hub.store.issue_local_cli_device_token("lead").unwrap();
    let (_, secret) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "remote", 60)
        .unwrap();
    let (_, remote) = hub
        .store
        .exchange_pairing_ticket(&secret, Some("peer".into()))
        .unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("owner".into(), 4310, Some(hub.store.clone())),
    );
    for (action, body) in [
        ("extend", json!({"add_runs":1})),
        ("close", json!({"status":"done"})),
    ] {
        let request = Request::post(format!("/api/tickets/local-ticket/{action}"))
            .header("host", "remote.example")
            .header("Tailscale-User-Login", "peer")
            .header("authorization", format!("Bearer {remote}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let result: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(result["message"], "Owner token required");
        let request = Request::post(format!("/api/tickets/local-ticket/{action}"))
            .header("host", "127.0.0.1:4310")
            .header("authorization", format!("Bearer {local}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
    }
    hub.close().await;
}

#[tokio::test]
async fn ticket_extension_rejects_device_and_missing_credentials() {
    let (_dir, hub, _rx) = test_hub().await;
    insert_ticket(&hub.store, "owner-only", "hub", "repo", 1, "active");
    let (_, secret) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "phone", 600)
        .unwrap();
    let (_, token) = hub
        .store
        .exchange_pairing_ticket(&secret, Some("user@tailnet".into()))
        .unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("owner".into(), 4310, Some(hub.store.clone())),
    );
    let request = |token: Option<&str>| {
        let mut builder = Request::post("/api/tickets/owner-only/extend")
            .header("host", "polyclave.tailnet.ts.net")
            .header("Tailscale-User-Login", "user@tailnet")
            .header("content-type", "application/json");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        builder
            .body(Body::from(json!({"add_runs":1}).to_string()))
            .unwrap()
    };
    assert_eq!(
        app.clone()
            .oneshot(request(Some(&token)))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.oneshot(request(None)).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    hub.close().await;
}

#[tokio::test]
async fn ticket_tool_accepts_original_budget_after_extension() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "replay", "make ticket")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let request = json!({"title":"Replay", "mandate": {
        "goal":"Fix bug", "allowed_paths":["hello.txt"],
        "forbidden_actions":[], "acceptance_criteria":["passes"]
    }, "max_runs":1});
    let created = hub
        .call_tool(&scope, "create_or_update_ticket", request.clone())
        .await
        .unwrap();
    let id = created["id"].as_str().unwrap();
    hub.store.extend_ticket_budget(id, 1).unwrap();
    let replayed = hub
        .call_tool(&scope, "create_or_update_ticket", request)
        .await
        .unwrap();
    assert_eq!(replayed["id"], created["id"]);
    assert_eq!(replayed["limit"], 2);
    hub.close().await;
}

#[tokio::test]
async fn extended_ticket_can_dispatch_a_previously_budget_refused_run() {
    let p = mesh_pair().await;
    insert_ticket(&p.primary.store, "t-extend", "hub", &p.repo, 1, "active");
    let scope = ToolScope::new(1, "hub", "hub", &p.repo);
    p.primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-extend", "req-first"),
        )
        .await
        .unwrap();
    assert!(p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-extend", "req-second")
        )
        .await
        .is_err());
    let response = daemon_router(&p.primary)
        .oneshot(authed_post(
            "/api/tickets/t-extend/extend",
            json!({"add_runs":1}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    p.primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-extend", "req-third"),
        )
        .await
        .unwrap();
    assert_eq!(p.remote.runs.list().unwrap().len(), 2);
    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}

#[tokio::test]
async fn owner_can_extend_exhausted_ticket_budget() {
    let (_dir, hub, _rx) = test_hub().await;
    insert_ticket(&hub.store, "extend-ticket", "hub", "repo", 1, "active");
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE tickets SET runs_used=1 WHERE id='extend-ticket'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(hub
        .store
        .hub_ticket_for_dispatch("hub", "extend-ticket", "repo")
        .is_err());
    let app = daemon_router(&hub);
    let path = "/api/tickets/extend-ticket/extend";
    for n in [0, 21] {
        assert_eq!(
            app.clone()
                .oneshot(authed_post(path, json!({"add_runs":n})))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        app.clone()
            .oneshot(authed_post(
                "/api/tickets/missing/extend",
                json!({"add_runs":1})
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    insert_ticket(&hub.store, "closed-ticket", "hub", "repo", 1, "done");
    assert_eq!(
        app.clone()
            .oneshot(authed_post(
                "/api/tickets/closed-ticket/extend",
                json!({"add_runs":1})
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        app.clone()
            .oneshot(authed_post(path, json!({"add_runs":1})))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert!(hub
        .store
        .hub_ticket_for_dispatch("hub", "extend-ticket", "repo")
        .is_ok());
    for _ in 0..4 {
        assert_eq!(
            app.clone()
                .oneshot(authed_post(path, json!({"add_runs":20})))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
    }
    assert_eq!(
        app.clone()
            .oneshot(authed_post(path, json!({"add_runs":19})))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert!(tool_list(true)
        .iter()
        .all(|tool| !tool["name"].as_str().unwrap().contains("extend")));
    hub.close().await;
}

#[tokio::test]
async fn role_settings_http_auth_roundtrip_and_validation() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let path = "/api/settings/role-presets";
    let request = |method: &str, uri: &str, body: Value, auth: bool| {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1:4310")
            .header("content-type", "application/json");
        if auth {
            builder = builder.header("authorization", "Bearer test-only");
        }
        builder.body(Body::from(body.to_string())).unwrap()
    };
    assert_eq!(
        app.clone()
            .oneshot(request("GET", path, json!({}), false))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let preset = json!({"role":"worker", "vendor":"codex", "model":"fixture", "reasoning_effort":"high", "updated_at":""});
    assert_eq!(
        app.clone()
            .oneshot(request("PUT", path, preset.clone(), true))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let response = app.clone().oneshot(authed_get(path)).await.unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value[0]["model"], "fixture");
    let policy = "/api/settings/review-policy";
    assert_eq!(
        app.clone()
            .oneshot(request(
                "PUT",
                policy,
                json!({"mode":"token_saver_blind", "blind_seats":[preset.clone()]}),
                true
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.clone()
            .oneshot(request(
                "PUT",
                policy,
                json!({"mode":"token_saver_blind", "blind_seats": vec![preset; 6]}),
                true
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        app.clone()
            .oneshot(request(
                "PUT",
                policy,
                json!({"mode":"milestone_cross_review", "blind_seats":[]}),
                true
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let response = app.oneshot(authed_get(policy)).await.unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["mode"], "milestone_cross_review");
    hub.close().await;
}

#[tokio::test]
async fn review_policy_http_round_trips_auto_gate() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let path = "/api/settings/review-policy";
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(path)
                .header("host", "127.0.0.1:4310")
                .header("authorization", "Bearer test-only")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"mode":"off", "blind_seats":[], "auto_gate_on_done":true}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app.oneshot(authed_get(path)).await.unwrap();
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["auto_gate_on_done"], true);
    hub.close().await;
}

#[tokio::test]
async fn review_policy_omitted_auto_gate_preserves_value() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
            true,
        )
        .unwrap();
    let response = daemon_router(&hub)
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/settings/review-policy")
                .header("host", "127.0.0.1:4310")
                .header("authorization", "Bearer test-only")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"mode":"off", "blind_seats":[]}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(hub.store.get_review_policy().unwrap().auto_gate_on_done);
    hub.close().await;
}

#[tokio::test]
async fn review_policy_http_defaults_scm_policy_and_rejects_unknown_values() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let put = |body: Value| {
        Request::builder()
            .method("PUT")
            .uri("/api/settings/review-policy")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let response = app
        .clone()
        .oneshot(put(json!({"mode":"off", "blind_seats":[]})))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["scm_policy"], "single_account");
    let response = app
        .oneshot(put(
            json!({"mode":"off", "blind_seats":[], "scm_policy":"unknown"}),
        ))
        .await
        .unwrap();
    assert!(response.status().is_client_error());
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_defaults_route_reports_policy_origin_reviewer_and_verification() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::Strict,
        )
        .unwrap();
    let app = daemon_router(&hub);
    let get = || authed_get(&format!("/api/runs/{run_id}/pr-gate-defaults"));
    let response = app.clone().oneshot(get()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["repo_slug"], "org/repo");
    assert_eq!(body["scm_policy"], "strict");
    assert_eq!(body["review_mode"], "off");
    assert_eq!(body["reviewer"]["vendor"], "claude");
    assert_eq!(body["reviewer"]["model"], "default");
    assert_eq!(body["branch"], format!("polyclave/{run_id}"));
    assert_eq!(body["pr_title"], "do it");
    hub.store
        .upsert_role_preset(RolePresetDto {
            role: AgentRole::Reviewer,
            vendor: Vendor::Claude,
            model: Some("review-model".into()),
            reasoning_effort: Some(polyclave_proto::ReasoningEffort::High),
            updated_at: String::new(),
        })
        .unwrap();
    let response = app.clone().oneshot(get()).await.unwrap();
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["reviewer"]["model"], "review-model");
    assert_eq!(body["reviewer"]["reasoning_effort"], "high");
    let id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE run_publish_origins SET urls_json='[]' WHERE run_id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    let response = app.clone().oneshot(get()).await.unwrap();
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(body["repo_slug"].is_null());
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    let response = app.clone().oneshot(get()).await.unwrap();
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["repo_slug"], "local/repo");
    let id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute("UPDATE runs SET result_sha=NULL WHERE id=?1", [&id])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        app.oneshot(get()).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    hub.close().await;
}

#[tokio::test]
async fn repository_override_defaults_and_local_fallback() {
    use polyclave_proto::{ProtectedMode, RepoScmSettingDto, ScmPolicy};
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_repo_scm_setting(RepoScmSettingDto {
            repo_slug: "Org/Repo".into(),
            protected_mode: Some(ProtectedMode::DesignatedMerger),
            merger_login: Some("reviewer".into()),
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    let app = daemon_router(&hub);
    let response = app
        .oneshot(authed_get(&format!("/api/runs/{run_id}/pr-gate-defaults")))
        .await
        .unwrap();
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["scm_policy"], "designated_merger");
    assert_eq!(body["merger_login"], "reviewer");
    let inputs = PrGateRunInputs {
        target_id: run_id.clone(),
        resume_gate_id: None,
        ticket_id: None,
        repo_cwd: None,
        hub_session_id: None,
        repo_slug: None,
        branch: None,
        job_branch: None,
        head_sha: None,
        pr_title: None,
        pr_body: None,
        is_high_risk: None,
        reviewers: None,
        review_mode: Some(ReviewMode::Off),
        work_list: None,
    };
    // A designated merger works through the bot account, so the gate needs a
    // configured SCM client (Part 3a); before it, this path needed none.
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    let (request, _, _) = hub.prepare_pr_gate_run(inputs).ok().unwrap();
    assert_eq!(request.scm_policy, ScmPolicy::DesignatedMerger);
    assert_eq!(request.merger_login.as_deref(), Some("reviewer"));
    let missing = Err(polyclave_hub::publish_origin::OriginRejection::Missing);
    assert_eq!(
        hub.effective_scm_policy(Some("org/repo"), ScmPolicy::SingleAccount, &missing)
            .ok()
            .unwrap(),
        (ScmPolicy::LocalOnly, None)
    );
    assert_eq!(
        hub.effective_scm_policy(None, ScmPolicy::Strict, &missing)
            .ok()
            .unwrap(),
        (ScmPolicy::Strict, None)
    );
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_http_and_tool_accept_omitted_repo_slug() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    let app = daemon_router(&hub);
    let response = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({}),
        ))
        .await
        .unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    let schema = tool_list(true);
    let gate = schema.iter().find(|t| t["name"] == "run_pr_gate").unwrap();
    assert!(!gate["inputSchema"]["required"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "repo_slug"));
    hub.close().await;
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.store
        .hub_enqueue("hub", "req-default-gate", "gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    assert!(hub
        .call_tool(
            &scope,
            "run_pr_gate",
            json!({"run_id":run_id, "branch":"polyclave/tool", "pr_title":"Gate"})
        )
        .await
        .is_ok());
    hub.close().await;
}

#[tokio::test]
async fn missing_origin_selects_local_without_credentials_and_strict_does_not_fallback() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    let snapshot_run_id = run_id.clone();
    hub.store.write(move |db| {
        db.execute("UPDATE run_publish_origins SET urls_json = '[]', push_urls_json = '[]' WHERE run_id = ?1", [&snapshot_run_id])?;
        Ok(())
    }).unwrap();
    let inputs = || PrGateRunInputs {
        target_id: run_id.clone(),
        resume_gate_id: None,
        ticket_id: None,
        repo_cwd: None,
        hub_session_id: None,
        repo_slug: None,
        branch: None,
        job_branch: None,
        head_sha: None,
        pr_title: None,
        pr_body: None,
        is_high_risk: None,
        reviewers: None,
        review_mode: Some(ReviewMode::Off),
        work_list: None,
    };
    let (req, _, run) = hub.prepare_pr_gate_run(inputs()).ok().unwrap();
    assert_eq!(req.scm_policy, polyclave_proto::ScmPolicy::LocalOnly);
    assert_eq!(req.repo_slug, "local/repo");
    assert_eq!(req.branch, format!("polyclave/{}", run.id));
    let snapshot_run_id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE run_publish_origins SET urls_json = ?1 WHERE run_id = ?2",
                rusqlite::params!["[\"https://example.org/repo.git\"]", snapshot_run_id],
            )?;
            Ok(())
        })
        .unwrap();
    let (req, _, _) = hub.prepare_pr_gate_run(inputs()).ok().unwrap();
    assert_eq!(req.scm_policy, polyclave_proto::ScmPolicy::LocalOnly);
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::Strict,
        )
        .unwrap();
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    let mut strict = inputs();
    strict.repo_slug = Some("org/repo".into());
    let (req, _, _) = hub.prepare_pr_gate_run(strict).ok().unwrap();
    assert_eq!(req.scm_policy, polyclave_proto::ScmPolicy::Strict);
    hub.close().await;
}

#[tokio::test]
async fn gate_preparation_uses_stored_policy_and_preserves_existing_snapshot() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::Strict,
        )
        .unwrap();
    let inputs = |target_id: String| PrGateRunInputs {
        target_id,
        resume_gate_id: None,
        ticket_id: None,
        repo_cwd: None,
        hub_session_id: None,
        repo_slug: Some("org/repo".into()),
        branch: None,
        job_branch: None,
        head_sha: None,
        pr_title: None,
        pr_body: None,
        is_high_risk: None,
        reviewers: None,
        review_mode: None,
        work_list: None,
    };
    let (req, _, _) = hub
        .prepare_pr_gate_run(inputs(run_id.clone()))
        .ok()
        .unwrap();
    assert_eq!(req.scm_policy, polyclave_proto::ScmPolicy::Strict);
    let gate = hub
        .store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id,
                repo_slug: req.repo_slug,
                branch: req.branch,
                base_sha: req.base_sha,
                head_sha: req.head_sha,
                touched_paths: req.touched_paths,
            },
            Some("off".into()),
            Some(req.scm_policy),
            None,
        )
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    let (rerun, _, _) = hub.prepare_pr_gate_run(inputs(gate.id)).ok().unwrap();
    assert_eq!(rerun.scm_policy, polyclave_proto::ScmPolicy::Strict);
    hub.close().await;
}

#[tokio::test]
async fn review_defaults_and_explicit_overrides_are_resolved_for_gate_and_council() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.set_council_participants(vec![CouncilParticipant {
        vendor: Vendor::Claude,
        model: "configured".into(),
        reasoning_effort: None,
        provider: Arc::new(MockCouncilProvider {
            summary: "plan".into(),
            vendor_leak_check: "never".into(),
        }),
    }]);
    let preset = RolePresetDto {
        role: AgentRole::Reviewer,
        vendor: Vendor::Claude,
        model: Some("preset".into()),
        reasoning_effort: Some(polyclave_proto::ReasoningEffort::High),
        updated_at: String::new(),
    };
    hub.store.upsert_role_preset(preset.clone()).unwrap();
    let inputs = |reviewers, review_mode| PrGateRunInputs {
        target_id: run_id.clone(),
        resume_gate_id: None,
        ticket_id: None,
        repo_cwd: None,
        hub_session_id: None,
        repo_slug: Some("org/repo".into()),
        branch: None,
        job_branch: None,
        head_sha: None,
        pr_title: None,
        pr_body: None,
        is_high_risk: None,
        reviewers,
        review_mode,
        work_list: None,
    };
    let (req, _, _) = hub.prepare_pr_gate_run(inputs(None, None)).ok().unwrap();
    assert_eq!(req.reviewers[0].model, "preset");
    assert_eq!(req.reviewers[0].reasoning_effort, preset.reasoning_effort);
    let explicit = ReviewerSpec {
        vendor: Vendor::Codex,
        model: "override".into(),
        reasoning_effort: None,
    };
    let (req, _, _) = hub
        .prepare_pr_gate_run(inputs(
            Some(vec![explicit]),
            Some(ReviewMode::TokenSaverBlind),
        ))
        .ok()
        .unwrap();
    assert_eq!(req.reviewers[0].model, "override");
    assert_eq!(req.review_mode, Some(ReviewMode::TokenSaverBlind));
    let participants = hub
        .resolve_policy_council_participants(
            dir.path().join("repo").to_str().unwrap(),
            vec![preset],
        )
        .unwrap();
    assert_eq!(participants[0].model, "preset");
    assert_eq!(
        participants[0].reasoning_effort,
        Some(polyclave_proto::ReasoningEffort::High)
    );
    hub.close().await;
}

async fn test_hub() -> (
    tempfile::TempDir,
    Hub,
    broadcast::Receiver<(String, StreamEvent)>,
) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("hello.txt"), "line1\nline2\nline3\n").unwrap();
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('api','API','openai_compat','[\"m1\"]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'api','m1','now')",
                [&repo_str],
            )?;
            Ok(())
        })
        .unwrap();
    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "fixture-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, rx) = broadcast::channel(64);
    let hub = Hub::new(
        store,
        runs,
        runner,
        "fixture-host".into(),
        dir.path().to_path_buf(),
        stream,
    )
    .await
    .unwrap();
    (dir, hub, rx)
}

struct MultiStepProvider {
    step: AtomicUsize,
}
impl HubModelProvider for MultiStepProvider {
    fn complete(
        &self,
        request: HubRequest,
        events: broadcast::Sender<ProviderEvent>,
    ) -> polyclave_hub::provider::ProviderFuture<'_> {
        let idx = self.step.fetch_add(1, Ordering::AcqRel);
        Box::pin(async move {
            match idx {
                0 => {
                    let _ = events.send(ProviderEvent::ToolDelta {
                        index: 0,
                        arguments: "{\"rel_path\":\"hello.txt\"".into(),
                    });
                    let _ = events.send(ProviderEvent::Finished);
                    Ok(HubReply {
                        calls: vec![
                            ToolCall {
                                id: "bad_json".into(),
                                kind: "function".into(),
                                function: FunctionCall {
                                    name: "read_repo_file".into(),
                                    arguments: "{not-json".into(),
                                },
                            },
                            ToolCall {
                                id: "good_read".into(),
                                kind: "function".into(),
                                function: FunctionCall {
                                    name: "read_repo_file".into(),
                                    arguments:
                                        r#"{"rel_path":"hello.txt","start_line":2,"end_line":2}"#
                                            .into(),
                                },
                            },
                        ],
                        ..Default::default()
                    })
                }
                _ => {
                    assert!(request
                        .messages
                        .iter()
                        .any(|m| m.role == Role::Tool && m.content.contains("valid JSON object")));
                    assert!(request
                        .messages
                        .iter()
                        .any(|m| m.role == Role::Tool && m.content.contains("line2")));
                    let _ = events.send(ProviderEvent::Text("done".into()));
                    let _ = events.send(ProviderEvent::Finished);
                    Ok(HubReply {
                        text: "done".into(),
                        usage: Some(
                            json!({"total_tokens": 12, "prompt_tokens": 8, "completion_tokens": 4}),
                        ),
                        ..Default::default()
                    })
                }
            }
        })
    }
}

#[tokio::test]
async fn api_turn_recovers_from_invalid_tool_json_forwards_tool_deltas_and_finishes_once() {
    let (_dir, hub, mut rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "req-1", "read line 2")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let messages = vec![
        ChatMessage::text(Role::System, SYSTEM),
        ChatMessage::text(Role::User, "read line 2"),
    ];
    let (ev_tx, ev_rx) = broadcast::channel(32);
    let relay = tokio::spawn(forward_events(hub.stream.clone(), "hub".into(), ev_rx));
    let stop = Stop::default();
    let provider = MultiStepProvider {
        step: AtomicUsize::new(0),
    };
    hub.api_turn(&provider, false, claim, "hub", messages, None, &stop, ev_tx)
        .await
        .unwrap();
    let _ = relay.await;
    let mut forwarded = Vec::new();
    while let Ok((_, ev)) = rx.try_recv() {
        forwarded.push(ev);
    }
    assert!(forwarded
        .iter()
        .any(|e| matches!(e, StreamEvent::Tool(d) if d.kind == "tool_delta")));
    assert!(!forwarded
        .iter()
        .any(|e| matches!(e, StreamEvent::Agent(AgentEvent::Finished { .. }))));
    hub.close().await;
}

#[tokio::test]
async fn ticket_tool_creates_and_updates_and_schemas_include_expected_fields() {
    let (_dir, hub, _rx) = test_hub().await;
    let tools = tool_list(true);
    let read_tool = tools
        .iter()
        .find(|t| t["name"] == "read_repo_file")
        .unwrap();
    assert!(read_tool["inputSchema"]["properties"]["start_line"].is_object());
    assert!(read_tool["inputSchema"]["properties"]["end_line"].is_object());
    assert!(tools.iter().any(|t| t["name"] == "memory_propose"));

    hub.store
        .hub_enqueue("hub", "req-t", "make ticket")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let created = hub
        .tool(
            &scope,
            "create_or_update_ticket",
            json!({
                "title": "Initial",
                "mandate": {
                    "goal": "Fix bug",
                    "allowed_paths": ["hello.txt"],
                    "forbidden_actions": ["none"],
                    "acceptance_criteria": ["passes"]
                }
            }),
        )
        .unwrap();
    let ticket_id = created["id"].as_str().unwrap().to_owned();
    let updated = hub
        .tool(
            &scope,
            "create_or_update_ticket",
            json!({"ticket_id": ticket_id, "title": "Updated", "status": "done"}),
        )
        .unwrap();
    assert_eq!(updated["title"], "Updated");
    assert_eq!(updated["status"], "done");
    hub.close().await;
}

#[tokio::test]
async fn http_routes_record_profile_changes_return_json_errors_and_report_usage() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = router(hub.clone());

    let bad = app
        .clone()
        .oneshot(
            Request::post("/sessions/missing/profile")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"profile_id":"api","model":"m1"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::NOT_FOUND);
    let bad_body: Value =
        serde_json::from_slice(&bad.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(bad_body["code"], "not_found");

    let ok = app
        .clone()
        .oneshot(
            Request::post("/sessions/hub/profile")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"profile_id":"api","model":"m1"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let changes = hub.store.changes(None).unwrap();
    assert!(
        matches!(changes, polyclave_store::Changes::Events(ref ev) if ev.iter().any(|e| e.topic == ChangeTopic::Inbox))
    );

    hub.store
        .write(|db| {
            db.execute(
                "INSERT INTO messages(session_id,source,text,metadata_json,provider_label,created_at)
                 VALUES('hub','agent','hi','{\"usage\":{\"total_tokens\":42,\"prompt_tokens\":30,\"completion_tokens\":12,\"cost\":0.01}}','deepseek',strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let usage_res = app
        .oneshot(Request::get("/usage").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(usage_res.status(), StatusCode::OK);
    let usage_body: Value =
        serde_json::from_slice(&usage_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(usage_body[0]["vendor"], "DeepSeek");
    assert_eq!(usage_body[0]["tokens"], 42);
    hub.close().await;
}

#[tokio::test]
async fn hub_close_cancels_active_session_and_emits_shutdown() {
    let (_dir, hub, mut rx) = test_hub().await;
    let stop = Stop::default();
    hub.lifecycle.sessions.lock().unwrap().insert(
        "hub".into(),
        SessionDispatch {
            stop: stop.clone(),
            kicked: false,
        },
    );
    let hub_clone = hub.clone();
    let closer = tokio::spawn(async move { hub_clone.close().await });
    stop.wait().await;
    hub.lifecycle.sessions.lock().unwrap().clear();
    hub.lifecycle.drained.notify_waiters();
    closer.await.unwrap();
    let mut saw_shutdown = false;
    while let Ok((_, ev)) = rx.try_recv() {
        if matches!(ev, StreamEvent::Shutdown) {
            saw_shutdown = true;
        }
    }
    assert!(saw_shutdown);
}

struct MockCouncilProvider {
    summary: String,
    vendor_leak_check: String,
}
impl HubModelProvider for MockCouncilProvider {
    fn complete(
        &self,
        request: HubRequest,
        _events: broadcast::Sender<ProviderEvent>,
    ) -> polyclave_hub::provider::ProviderFuture<'_> {
        let summary = self.summary.clone();
        let leak = self.vendor_leak_check.clone();
        Box::pin(async move {
            assert!(!request.messages.iter().any(|m| m.content.contains(&leak)));
            Ok(HubReply {
                text: json!({
                    "summary": summary,
                    "approach": format!("Approach for {summary}"),
                    "touched_paths": ["src/lib.rs"],
                    "public_interface_changes": false,
                    "new_dependencies": [],
                    "security_sensitive": false,
                    "beyond_request": false,
                    "open_questions": [],
                    "pros": ["simple"],
                    "cons": []
                })
                .to_string(),
                ..Default::default()
            })
        })
    }
}

#[derive(Default)]
struct MockScmState {
    open_error: Mutex<Option<String>>,
    protection_error: Mutex<Option<bool>>,
    protection_without_reviews: Mutex<bool>,
    disabled_nodes: Mutex<Vec<String>>,
    enabled_nodes: Mutex<Vec<(String, String)>>,
    merged_nodes: Mutex<Vec<(String, String)>>,
    submitted_reviews: Mutex<Vec<SubmitReviewRequest>>,
    /// The head this stand-in reports for the PR. `None` keeps the old fixed
    /// value, so tests that do not approve anything are unchanged.
    head_sha: Mutex<Option<String>>,
    merge_state_status: Mutex<Option<String>>,
}

struct MockScmClient {
    state: Arc<MockScmState>,
    polled: Option<Arc<Notify>>,
}

impl ScmClient for MockScmClient {
    fn apply_branch_protection<'a>(
        &'a self,
        _repo: &'a str,
        _base: &'a str,
    ) -> BoxFuture<'a, std::result::Result<polyclave_hub::scm::ProtectionOutcome, ScmError>> {
        Box::pin(async move {
            if *self.state.protection_without_reviews.lock().unwrap() {
                return Err(ScmError::ProtectionWithoutReviews);
            }
            match *self.state.protection_error.lock().unwrap() {
                Some(plan) => Err(ScmError::ProtectionForbidden { plan }),
                None => Ok(polyclave_hub::scm::ProtectionOutcome {
                    required_approving_review_count: 1,
                }),
            }
        })
    }
    fn preflight_repo<'a>(
        &'a self,
        _repo_slug: &'a str,
        base_branch: &'a str,
        _policy: polyclave_proto::ScmPolicy,
    ) -> BoxFuture<'a, std::result::Result<PreflightReport, ScmError>> {
        let base_branch = base_branch.to_owned();
        Box::pin(async move {
            Ok(PreflightReport {
                bot_login: "polyclave-bot".into(),
                reviewer_login: "polyclave-reviewer".into(),
                default_branch: base_branch,
                branch_protected: true,
                approval_required: true,
                required_approving_review_count: 1,
                squash_merge_allowed: true,
                merge_commit_allowed: false,
                rebase_merge_allowed: false,
                auto_merge_allowed: true,
                passed: true,
                issues: Vec::new(),
            })
        })
    }

    fn open_or_find_pr<'a>(
        &'a self,
        req: OpenPrRequest,
    ) -> BoxFuture<'a, std::result::Result<PullRequestInfo, ScmError>> {
        Box::pin(async move {
            if let Some(message) = self.state.open_error.lock().unwrap().clone() {
                return Err(ScmError::Http {
                    op: "open",
                    status: 500,
                    message,
                });
            }
            Ok(PullRequestInfo {
                number: 42,
                node_id: "PR_node_42".into(),
                head_sha: format!("head-for-{}", req.head_branch),
                state: "open".into(),
                html_url: "https://github.com/org/repo/pull/42".into(),
                created: true,
            })
        })
    }

    fn submit_review<'a>(
        &'a self,
        req: SubmitReviewRequest,
    ) -> BoxFuture<'a, std::result::Result<SubmittedReview, ScmError>> {
        let state = self.state.clone();
        Box::pin(async move {
            let commit_id = req.reviewed_sha.clone();
            state.submitted_reviews.lock().unwrap().push(req);
            Ok(SubmittedReview {
                id: 9001,
                commit_id,
                state: "APPROVED".into(),
                html_url: "https://github.com/org/repo/pull/42#pullrequestreview-9001".into(),
            })
        })
    }

    fn enable_auto_merge<'a>(
        &'a self,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        let state = self.state.clone();
        let node = pr_node_id.to_owned();
        let sha = expected_head_oid.to_owned();
        Box::pin(async move {
            state.enabled_nodes.lock().unwrap().push((node, sha));
            Ok(())
        })
    }

    fn disable_auto_merge<'a>(
        &'a self,
        pr_node_id: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        let state = self.state.clone();
        let node = pr_node_id.to_owned();
        Box::pin(async move {
            state.disabled_nodes.lock().unwrap().push(node);
            Ok(())
        })
    }

    fn merge_pull_request<'a>(
        &'a self,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        let state = self.state.clone();
        let node = pr_node_id.to_owned();
        let sha = expected_head_oid.to_owned();
        Box::pin(async move {
            state.merged_nodes.lock().unwrap().push((node, sha));
            Ok(())
        })
    }

    fn get_pr_state<'a>(
        &'a self,
        _repo_slug: &'a str,
        pr_number: u64,
    ) -> BoxFuture<'a, std::result::Result<PrState, ScmError>> {
        let polled = self.polled.clone();
        Box::pin(async move {
            if let Some(notify) = polled {
                notify.notify_waiters();
            }
            Ok(PrState {
                number: pr_number,
                node_id: format!("PR_node_{pr_number}"),
                state: "open".into(),
                merged: false,
                merged_by: None,
                mergeable: Some(true),
                mergeable_state: Some("clean".into()),
                merge_state_status: self.state.merge_state_status.lock().unwrap().clone(),
                head_sha: self
                    .state
                    .head_sha
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| "sha_observed".to_owned()),
                auto_merge_enabled: true,
                html_url: format!("https://github.com/org/repo/pull/{pr_number}"),
            })
        })
    }

    fn list_pr_checks_and_comments<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
        _head_sha: &'a str,
    ) -> BoxFuture<'a, std::result::Result<PrChecksAndComments, ScmError>> {
        Box::pin(async move {
            Ok(PrChecksAndComments {
                check_runs: Vec::new(),
                checks_complete: true,
                comments: vec![polyclave_hub::scm::PrCommentInfo {
                    id: 501,
                    author_login: "alice".into(),
                    body: "Looks good to me".into(),
                    created_at: "2026-11-27T00:00:00Z".into(),
                }],
                reviews: Vec::new(),
            })
        })
    }
}

const COMPLETE_TEST_REVIEW_REPORT: &str = "## Callers\nNo unchanged callers affected.\n\n## Safety constraints\nMatches ticket mandate and prior safety rules.\n\n## Frequency claims\nExecuted once per gate round.\n\nVERDICT: APPROVE";

struct MockReviewer;
impl ReviewerExecutor for MockReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> HubResult<()> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, HubResult<ReviewOutcome>> {
        Box::pin(async move {
            assert!(req.worktree_path.exists());
            Ok(ReviewOutcome {
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: COMPLETE_TEST_REVIEW_REPORT.into(),
            })
        })
    }
}

struct MockPusher {
    pushed: Mutex<Vec<(String, String)>>,
    /// The base branches the gate asked about before pushing anything.
    base_checked: Mutex<Vec<String>>,
}
impl MockPusher {
    fn new() -> Self {
        Self {
            pushed: Mutex::new(Vec::new()),
            base_checked: Mutex::new(Vec::new()),
        }
    }
}
impl MirrorPusher for MockPusher {
    fn confirm_review_base<'a>(
        &'a self,
        _target: &'a polyclave_hub::publish_origin::PublishTarget,
        _mirror_path: &'a FsPath,
        _base_branch: &'a str,
        _base_sha: &'a str,
    ) -> BoxFuture<'a, HubResult<()>> {
        self.base_checked
            .lock()
            .unwrap()
            .push(_base_branch.to_owned());
        Box::pin(async { Ok(()) })
    }
    fn push_verified_sha<'a>(
        &'a self,
        _target: &'a polyclave_hub::publish_origin::PublishTarget,
        _mirror_path: &'a FsPath,
        sha: &'a str,
        branch: &'a str,
        _expected_remote_tip: Option<&'a str>,
    ) -> BoxFuture<'a, HubResult<()>> {
        self.pushed
            .lock()
            .unwrap()
            .push((sha.to_owned(), branch.to_owned()));
        Box::pin(async { Ok(()) })
    }
}

fn daemon_router(hub: &Hub) -> Router {
    crate::routes::router(
        crate::routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::new("test-only".into(), 4310),
    )
}

fn authed_get(uri: &str) -> Request<Body> {
    Request::get(uri)
        .header("host", "127.0.0.1:4310")
        .header("authorization", "Bearer test-only")
        .body(Body::empty())
        .unwrap()
}

fn authed_post(uri: &str, body: Value) -> Request<Body> {
    Request::post(uri)
        .header("host", "127.0.0.1:4310")
        .header("authorization", "Bearer test-only")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn git_cmd(dir: &FsPath, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Builds a Run whose result comes from the real promotion path: the host
/// mirror admits the Run, the Worker pushes its attempt branch, R1 classifies
/// the tip as Done, and `sync_done` promotes it to `refs/heads/polyclave/<id>`.
fn setup_git_run_fixture(dir: &FsPath, hub: &Hub) -> (String, String, String) {
    let repo = polyclave_os::canonical_real_path(&dir.join("repo")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub fn v() -> i32 { 1 }\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "initial"]);

    let run_id = "ra0000ad1".to_owned();
    let mirrors = MirrorManager::new(dir).unwrap();
    let run_git = mirrors.admit(&repo, &run_id, "main").unwrap();
    let base_sha = run_git.base.clone();
    let attempt = polyclave_core::mirror::AttemptGit {
        run: run_git.clone(),
        number: 1,
    };

    let work = dir.join("work");
    git_cmd(
        dir,
        &["clone", repo.to_str().unwrap(), work.to_str().unwrap()],
    );
    git_cmd(&work, &["config", "user.name", "Worker"]);
    git_cmd(&work, &["config", "user.email", "worker@example.invalid"]);
    std::fs::write(work.join("src/lib.rs"), "pub fn v() -> i32 { 2 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "change",
            "--trailer",
            &format!("Run-Id: {run_id}"),
        ],
    );
    let tip = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git.mirror.to_str().unwrap(),
            &format!("HEAD:{}", attempt.full_ref()),
        ],
    );

    // R1: the accepted receipt SHA, the mirror tip and the trailers agree.
    let verdict = polyclave_core::classify::classify_run(
        polyclave_proto::WriterCheck::Excluded,
        Some(&tip),
        mirrors.reconcile(&attempt),
    );
    assert_eq!(
        verdict.status,
        polyclave_proto::RunStatus::Done,
        "{verdict:?}"
    );
    let head_sha = verdict.result_sha.clone().unwrap();
    mirrors.sync_done(&attempt, &head_sha).unwrap();
    assert_eq!(
        git_cmd(
            &repo,
            &["rev-parse", &format!("refs/heads/polyclave/{run_id}")]
        ),
        head_sha
    );

    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_str = run_git.mirror.to_str().unwrap().to_owned();
    let base_clone = base_sha.clone();
    let head_clone = head_sha.clone();
    let run_clone = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-gate','Worker','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-gate','hub',?1,'Gate test','{\"goal\":\"g\",\"allowed_paths\":[\"src/**\"],\"forbidden_actions\":[],\"acceptance_criteria\":[]}','explicit_user',4,1,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,'t-gate','hub','w-gate','req-gate',?2,'codex','gpt-5','do it',?3,'main',?4,?5,?5,'done',71,'agent','now','now')",
                params![run_clone, repo_str, mirror_str, base_clone, head_clone],
            )?;
            // The provenance the gate requires: the accepted Attempt, the turn
            // that reported it, and R1's accepted receipt for exactly this SHA.
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(71,?1,1,?2,?3,'completed','now','now')",
                params![run_clone, format!("agent/{run_clone}/a1"), repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(71,'w-gate',?1,71,'start','completed','authorized','host','boot','tok-71','now','now')",
                [&run_clone],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,71,71,1,?2,'now')",
                params![run_clone, format!("{{\"sha\":\"{head_clone}\",\"tests\":null}}")],
            )?;
            polyclave_store::insert_run_origin_snapshot(
                db,
                &run_clone,
                &polyclave_store::OriginSnapshot {
                    urls: vec!["https://github.com/org/repo.git".into()],
                    push_urls: vec![],
                },
            )?;
            Ok(())
        })
        .unwrap();
    (run_id, base_sha, head_sha)
}

fn gate_offer_counts(hub: &Hub, run_id: &str) -> (i64, i64) {
    let id = run_id.to_owned();
    hub.store
        .read(move |db| {
            let messages = db.query_row(
                "SELECT COUNT(*) FROM hub_input_requests WHERE request_id=?1",
                [format!("pr_gate_offer:{id}")],
                |r| r.get(0),
            )?;
            let gates = db.query_row(
                "SELECT COUNT(*) FROM pr_gates WHERE run_id=?1",
                [&id],
                |r| r.get(0),
            )?;
            Ok((messages, gates))
        })
        .unwrap()
}

#[tokio::test]
async fn done_gate_offer_is_idempotent_and_disabled_by_default() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.offer_pr_gate_for_done(&run_id).await;
    hub.offer_pr_gate_for_done(&run_id).await;
    hub.recover_pr_gate_offers().await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    let id = run_id.clone();
    let text: String = hub.store.read(move |db| Ok(db.query_row("SELECT m.text FROM messages m JOIN hub_input_requests i ON i.message_id=m.id WHERE i.request_id=?1", [format!("pr_gate_offer:{id}")], |r| r.get(0))?)).unwrap();
    assert_eq!(text, format!("Run {run_id} finished R1 host verification (not a review); open a PR gate for independent review (daily_heterogeneous, single_account)"));
    hub.close().await;
}

#[tokio::test]
async fn unverified_done_run_has_no_gate_offer() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .write(|db| {
            db.execute("UPDATE results SET accepted=0", [])?;
            Ok(())
        })
        .unwrap();
    hub.offer_pr_gate_for_done(&run_id).await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (0, 0));
    hub.close().await;
}

#[tokio::test]
async fn automatic_gate_requires_ticket_allowed_paths() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .write(|db| {
            db.execute("UPDATE tickets SET mandate_json='{}' WHERE id='t-gate'", [])?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::LocalOnly,
            true,
        )
        .unwrap();
    hub.offer_pr_gate_for_done(&run_id).await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    hub.close().await;
}

#[tokio::test]
async fn automatic_gate_starts_once_across_recovery() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::LocalOnly,
            true,
        )
        .unwrap();
    hub.offer_pr_gate_for_done(&run_id).await;
    hub.offer_pr_gate_for_done(&run_id).await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 1));
    let store = hub.store.clone();
    let runs = hub.runs.clone();
    let runner = hub.runner.clone();
    hub.close().await;
    let (stream, _) = broadcast::channel(64);
    let restarted = Hub::new(
        store,
        runs,
        runner,
        "restart".into(),
        dir.path().to_path_buf(),
        stream,
    )
    .await
    .unwrap();
    restarted.recover_pr_gate_offers().await;
    assert_eq!(gate_offer_counts(&restarted, &run_id), (1, 1));
    restarted.close().await;
}

#[tokio::test]
async fn strict_missing_origin_offers_explanation_and_never_auto_starts() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::Strict,
            true,
        )
        .unwrap();
    let id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute("DELETE FROM run_publish_origins WHERE run_id=?1", [&id])?;
            Ok(())
        })
        .unwrap();
    hub.offer_pr_gate_for_done(&run_id).await;
    hub.recover_pr_gate_offers().await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    let text: String = hub.store.read(move |db| Ok(db.query_row("SELECT m.text FROM messages m JOIN hub_input_requests i ON i.message_id=m.id WHERE i.request_id=?1", [format!("pr_gate_offer:{run_id}")], |r| r.get(0))?)).unwrap();
    assert!(text.contains("strict policy needs a GitHub origin"));
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_refuses_a_run_with_only_an_observed_sha() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, base_sha, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    // A second Run of the same ticket whose tip was observed but never verified.
    let mirror: String = hub
        .store
        .read({
            let run_id = run_id.clone();
            move |db| {
                Ok(db.query_row(
                    "SELECT mirror_remote FROM runs WHERE id=?1",
                    [&run_id],
                    |r| r.get(0),
                )?)
            }
        })
        .unwrap();
    let repo = hub.runs.get(&run_id).unwrap().repo_cwd;
    let observed = head_sha.clone();
    let base = base_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-gate-2','Worker 2','worker','codex',?1,'api','gpt-5','now')",
                [&repo],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,status,created_at,updated_at)
                 VALUES('ra0000ad2','t-gate','hub','w-gate-2','req-gate-2',?1,'codex','gpt-5','do it',?2,'main',?3,?4,'needs_review','now','now')",
                params![repo, mirror, base, observed],
            )?;
            Ok(())
        })
        .unwrap();

    // The revise executor's SHA source refuses an observed-only Run.
    let unverified = hub.runs.get("ra0000ad2").unwrap();
    assert_eq!(unverified.observed_sha.as_deref(), Some(head_sha.as_str()));
    assert!(verified_result_sha(&hub.runs, &unverified).is_err());
    assert_eq!(
        verified_result_sha(&hub.runs, &hub.runs.get(&run_id).unwrap()).unwrap(),
        head_sha
    );

    let pusher = Arc::new(MockPusher::new());
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(pusher.clone());
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);
    let app = daemon_router(&hub);
    // Neither the observed tip nor a caller-supplied head_sha can stand in for
    // a verified result.
    for body in [
        json!({"repo_slug": "org/repo", "branch": "feat/unverified"}),
        json!({"repo_slug": "org/repo", "branch": "feat/unverified", "head_sha": head_sha}),
    ] {
        let res = app
            .clone()
            .oneshot(authed_post("/api/pr-gates/ra0000ad2/run", body))
            .await
            .unwrap();
        assert!(res.status().is_client_error(), "{}", res.status());
    }
    let res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({"repo_slug": "org/repo", "branch": "feat/other", "head_sha": base_sha}),
        ))
        .await
        .unwrap();
    assert!(res.status().is_client_error(), "{}", res.status());
    assert!(pusher.pushed.lock().unwrap().is_empty());
    hub.close().await;
}

/// A Run whose Worker pushed an attempt branch R1 never accepted: the commit
/// carries no `Run-Id` trailer, there is no `submit_result` receipt, and the
/// Run sits in `needs_review`.
fn setup_unreceipted_run(dir: &FsPath, hub: &Hub, run_id: &str, attempt_id: i64) -> String {
    let repo = polyclave_os::canonical_real_path(&dir.join("repo")).unwrap();
    let mirrors = MirrorManager::new(dir).unwrap();
    let run_git = mirrors.admit(&repo, run_id, "main").unwrap();
    let attempt = polyclave_core::mirror::AttemptGit {
        run: run_git.clone(),
        number: 1,
    };
    let work = dir.join(format!("work-{run_id}"));
    git_cmd(
        dir,
        &["clone", repo.to_str().unwrap(), work.to_str().unwrap()],
    );
    git_cmd(&work, &["config", "user.name", "Worker"]);
    git_cmd(&work, &["config", "user.email", "worker@example.invalid"]);
    std::fs::write(work.join("src/lib.rs"), "pub fn v() -> i32 { 3 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(&work, &["commit", "-m", "untrailed change"]);
    let tip = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git.mirror.to_str().unwrap(),
            &format!("HEAD:{}", attempt.full_ref()),
        ],
    );
    // R1 refuses this tip; nothing accepted it.
    match mirrors.reconcile(&attempt) {
        polyclave_core::classify::BranchCheck::Present {
            problem: Some(_), ..
        } => (),
        other => panic!("expected an unexplained tip, got {other:?}"),
    }

    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_str = run_git.mirror.to_str().unwrap().to_owned();
    let base = run_git.base.clone();
    let tip_row = tip.clone();
    let id = run_id.to_owned();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES(?1,?1,'worker','codex',?2,'api','gpt-5','now')",
                params![format!("w-{id}"), repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,status,current_attempt,created_at,updated_at)
                 VALUES(?1,'t-gate','hub',?2,?3,?4,'codex','gpt-5','do it',?5,'main',?6,?7,'needs_review',1,'now','now')",
                params![
                    id.clone(),
                    format!("w-{id}"),
                    format!("req-{id}"),
                    repo_str,
                    mirror_str,
                    base,
                    tip_row
                ],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(?1,?2,1,?3,?4,'interrupted','now','now')",
                params![
                    attempt_id,
                    id,
                    format!("agent/{id}/a1"),
                    format!("work-{id}")
                ],
            )?;
            Ok(())
        })
        .unwrap();
    tip
}

/// The workspace builds `polyclave-fake-agent` for the core suite; in a clean
/// CI run `polyclaved` tests may run before `polyclave-core`, so build it on
/// demand once and locate the exact executable from Cargo's JSON output.
fn fake_agent_binary() -> std::path::PathBuf {
    static BIN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    BIN.get_or_init(|| {
        let out = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "--message-format=json",
                "-p",
                "polyclave-core",
                "--bin",
                "polyclave-fake-agent",
            ])
            .output()
            .expect("failed to invoke cargo build for polyclave-fake-agent");
        assert!(
            out.status.success(),
            "cargo build polyclave-fake-agent failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let path = stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find_map(|msg| {
                if msg.get("reason")?.as_str()? != "compiler-artifact" {
                    return None;
                }
                if msg.get("target")?.get("name")?.as_str()? != "polyclave-fake-agent" {
                    return None;
                }
                msg.get("executable")?
                    .as_str()
                    .map(std::path::PathBuf::from)
            })
            .expect("cargo build JSON output missing polyclave-fake-agent executable");
        assert!(
            path.is_file(),
            "the offline Worker fixture is missing: {}",
            path.display()
        );
        path
    })
    .clone()
}

/// A Hub whose TurnRunner really spawns the offline Worker fixture and whose MCP
/// server really accepts its receipt: the whole A -> B chain, no test double.
async fn worker_hub() -> (
    tempfile::TempDir,
    Hub,
    String,
    tokio::task::JoinHandle<std::io::Result<()>>,
) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::write(repo.join("README.md"), "base\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "base"]);
    let repo = polyclave_os::canonical_real_path(&repo).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    let repo_row = repo_str.clone();
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','Fixture','codex_cli','[]','now')",
                [],
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'p','fixture','now')",
                [&repo_row],
            )?;
            Ok(())
        })
        .unwrap();
    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let host = "revision-suite".to_owned();
    let (addr, server) =
        polyclave_adapters::mcp::Mcp::new(store.clone(), host.clone(), Arc::new(runs.clone()))
            .listen()
            .await
            .unwrap();
    let fake = fake_agent_binary();
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        host,
        RunnerConfig {
            supervisor: fake.clone(),
            mcp_url: format!("http://{addr}/mcp"),
            codex: fake,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = broadcast::channel(64);
    let hub = Hub::new(
        store,
        runs,
        runner,
        "fixture-host".into(),
        dir.path().to_path_buf(),
        stream,
    )
    .await
    .unwrap();
    (dir, hub, repo_str, server)
}

/// `(id, attempt_no)` for every Attempt of a Run, in order.
fn attempts_of(hub: &Hub, run_id: &str) -> Vec<(i64, u32)> {
    hub.store
        .read({
            let run_id = run_id.to_owned();
            move |db| {
                let mut stmt = db.prepare(
                    "SELECT id,attempt_no FROM attempts WHERE run_id=?1 ORDER BY attempt_no",
                )?;
                let rows = stmt
                    .query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            }
        })
        .unwrap()
}

/// One Worker turn through the production scheduler.
async fn run_turn(
    hub: &Hub,
    run_id: &str,
    mode: TurnMode,
    prompt: &str,
) -> polyclave_proto::RunDto {
    let job = hub
        .runner
        .schedule(run_id, mode, prompt.to_owned())
        .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(60),
        tokio::task::spawn_blocking(move || job.join().unwrap()),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap()
}

/// Item 2.3: a PR-gate revision is a new Attempt branched from the verified
/// SHA, and it needs its own receipt. Without one, the previous SHA and the
/// previous approval are not reused.
#[tokio::test]
async fn pr_gate_revision_turns_a_verified_run_into_a_new_attempt_with_its_own_receipt() {
    let (dir, hub, repo, server) = worker_hub().await;
    let message = hub
        .store
        .hub_enqueue("hub", "req-revision", "change the loader")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            message.id,
            "Revision",
            json!({
                "goal": "change the loader",
                "allowed_paths": ["result-*.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            4,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept_local_worker(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            request_id: "req-revision".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: std::path::PathBuf::from(&repo),
            instructions: "Fixture: first delivery".into(),
            base_branch: "main".into(),
            ticket_id: Some(ticket.id.clone()),
            review_only: false,
        })
        .unwrap();
    let run_id = run.id.clone();
    let a = run_turn(&hub, &run_id, TurnMode::Start, "Fixture: first delivery").await;
    assert_eq!(a.status, polyclave_proto::RunStatus::Done, "{a:?}");
    let a_sha = a.result_sha.clone().expect("A is verified");
    assert_eq!(a.current_attempt, 1);

    let gate = hub
        .store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id: run_id.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/revision".into(),
            base_sha: a.base_sha.clone(),
            head_sha: a_sha.clone(),
            touched_paths: vec!["result-*.txt".into()],
        })
        .unwrap();

    // The real executor: a new Attempt from A, then a Worker turn in it.
    let executor = HostWorkerReviseExecutor {
        runner: hub.runner.clone(),
    };
    let b_sha = executor
        .revise_pr(&gate, "Please extend the change")
        .await
        .unwrap();
    assert_ne!(b_sha, a_sha, "the revision delivered a new commit");

    let revised = hub.runs.get(&run_id).unwrap();
    assert_eq!(
        revised.status,
        polyclave_proto::RunStatus::Done,
        "{revised:?}"
    );
    assert_eq!(revised.result_sha.as_deref(), Some(b_sha.as_str()));
    assert_eq!(
        revised.result_source,
        Some(polyclave_proto::ResultSource::Agent)
    );
    assert_eq!(revised.current_attempt, 2);
    assert_eq!(
        revised.base_sha, a.base_sha,
        "the reviewed baseline never moves"
    );
    let attempts = attempts_of(&hub, &run_id);
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[1].1, 2);
    assert_eq!(
        hub.store
            .attempt_from_sha(attempts[1].0)
            .unwrap()
            .as_deref(),
        Some(a_sha.as_str()),
        "the revision branched from A"
    );
    assert_eq!(
        revised.accepted_attempt_id,
        Some(attempts[1].0),
        "B has its own accepted receipt, not A's"
    );
    assert_eq!(
        verified_result_sha(&hub.runs, &revised).unwrap(),
        b_sha,
        "the gate publishes B"
    );

    // A revision that submits no receipt never falls back to B, and the Run is
    // left for a human instead.
    let failed = executor
        .revise_pr(&gate, "Fixture: no receipt")
        .await
        .unwrap_err();
    assert!(matches!(failed, Error::Policy), "{failed:?}");
    let stalled = hub.runs.get(&run_id).unwrap();
    assert_eq!(stalled.status, polyclave_proto::RunStatus::NeedsReview);
    assert_eq!(stalled.result_sha, None, "B is not reused as a result");
    // The unpublished tip is a new commit nobody accepted: neither A nor B can
    // stand in for it.
    let observed = stalled.observed_sha.clone().expect("the pushed tip");
    assert_ne!(observed, a_sha);
    assert_ne!(observed, b_sha);
    assert!(verified_result_sha(&hub.runs, &stalled).is_err());
    let attempts = attempts_of(&hub, &run_id);
    assert_eq!(attempts.len(), 3);
    assert_eq!(
        hub.store
            .attempt_from_sha(attempts[2].0)
            .unwrap()
            .as_deref(),
        Some(b_sha.as_str())
    );
    let receipts: i64 = hub
        .store
        .read({
            let attempt = attempts[2].0;
            move |db| {
                Ok(db.query_row(
                    "SELECT COUNT(*) FROM results WHERE attempt_id=?1 AND accepted=1",
                    [attempt],
                    |r| r.get(0),
                )?)
            }
        })
        .unwrap();
    assert_eq!(receipts, 0, "the third Attempt has no accepted receipt");

    server.abort();
    hub.close().await;
    drop(dir);
}

struct StaticHubProvider;
impl HubModelProvider for StaticHubProvider {
    fn complete(
        &self,
        _request: HubRequest,
        events: broadcast::Sender<ProviderEvent>,
    ) -> polyclave_hub::provider::ProviderFuture<'_> {
        Box::pin(async move {
            let _ = events.send(ProviderEvent::Text("ok".into()));
            let _ = events.send(ProviderEvent::Finished);
            Ok(HubReply {
                text: "ok".into(),
                ..Default::default()
            })
        })
    }
}

#[tokio::test]
async fn claim_error_preserves_a_concurrent_kick() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.set_test_provider(Arc::new(StaticHubProvider));
    let message = hub
        .store
        .hub_enqueue("hub", "claim-fault", "queued")
        .unwrap();
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *hub.lifecycle.claim_fault.lock().unwrap() = Some((entered_tx, release_rx));
    hub.kick("hub".into());
    tokio::time::timeout(Duration::from_secs(10), entered_rx)
        .await
        .unwrap()
        .unwrap();
    hub.kick("hub".into());
    let drained = hub.lifecycle.drained.notified();
    tokio::pin!(drained);
    drained.as_mut().enable();
    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), drained)
        .await
        .unwrap();
    let messages = hub.store.hub_messages("hub").unwrap();
    assert!(messages
        .iter()
        .find(|m| m.id == message.id)
        .unwrap()
        .turn_id
        .is_some());
    assert!(!hub.lifecycle.sessions.lock().unwrap().contains_key("hub"));
    hub.close().await;
}

/// Item 2.6: the daemon starts with an empty database; two projects are
/// registered afterwards. Each SCM event goes to the Hub that owns the Run, wakes
/// that Hub, and is stored with the host-observation identity.
#[tokio::test]
async fn scm_events_route_to_the_owning_hub_and_wake_it() {
    let (dir, hub, _rx) = test_hub().await;
    hub.set_test_provider(Arc::new(StaticHubProvider));
    let mut owners = Vec::new();
    for (suffix, slug) in [("a", "org/repo-a"), ("b", "org/repo-b")] {
        let hub_id = format!("hub-{suffix}");
        let worker = format!("w-{suffix}");
        let ticket = format!("t-{suffix}");
        let run = format!("run-{suffix}");
        let repo = dir.path().join(format!("repo-{suffix}"));
        let repo_str = repo.to_str().unwrap().to_owned();
        let (hub_id_row, worker_row, ticket_row, run_row) =
            (hub_id.clone(), worker.clone(), ticket.clone(), run.clone());
        let store = hub.store.clone();
        let gate_store = store.clone();
        store
            .write(move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,?1,'hub',?2,'api','gpt-5','now')",
                    params![hub_id_row, repo_str],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,?1,'worker',?2,'api','gpt-5','now')",
                    params![worker_row, repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES(?1,?2,?3,'Project','{\"goal\":\"g\",\"allowed_paths\":[\"src/**\"]}','explicit_user',4,1,'active','now','now')",
                    params![ticket_row, hub_id_row, repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,'req',?5,'codex','gpt-5','do it','origin','main','base','done','now','now')",
                    params![run_row, ticket_row, hub_id_row, worker_row, repo_str],
                )?;
                Ok(())
            })
            .unwrap();
        let gate = gate_store
            .create_pr_gate(polyclave_store::NewPrGate {
                run_id: run.clone(),
                repo_slug: slug.to_owned(),
                branch: "feat/x".into(),
                base_sha: "base".into(),
                head_sha: "sha_observed".into(),
                touched_paths: vec!["src/**".into()],
            })
            .unwrap();
        gate_store
            .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
            .unwrap();
        owners.push((hub_id, slug));
    }

    let scm = Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    });
    // The production observer: it wakes the owning Hub through `Hub::kick`.
    let events = hub.scm_observer(scm).poll_once().await.unwrap();
    assert_eq!(events.len(), 2, "{events:?}");

    let is_observation = |m: &polyclave_store::HubMessage| {
        m.source == "host"
            && m.metadata == Some(json!({"kind": polyclave_store::HOST_OBSERVATION_KIND}))
    };
    let is_expected_message = |m: &polyclave_store::HubMessage| {
        is_observation(m) || (m.source == "agent" && m.text == "ok")
    };

    for (owner, slug) in &owners {
        let other = if owner == "hub-a" { "hub-b" } else { "hub-a" };
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        let wake_diagnostics = |owner: &str| -> String {
            let messages = hub.store.hub_messages(owner).map(|messages| {
                messages
                    .into_iter()
                    .map(|m| (m.id, m.source, m.queued, m.turn_id, m.metadata))
                    .collect::<Vec<_>>()
            });
            let turns = hub.store.read(|db| {
                let mut query = db.prepare(
                    "SELECT id, status, end_reason FROM turns WHERE session_id=?1 ORDER BY id",
                )?;
                let rows = query.query_map([owner], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            });
            let registered = hub.lifecycle.sessions.lock().unwrap().contains_key(owner);
            format!("{owner} was not woken; messages (id, source, queued, turn_id, metadata): {messages:?}; turns (id, status, end_reason): {turns:?}; driver registered: {registered}")
        };
        // Being woken means the Hub driver claimed the queued observation.
        tokio::time::timeout_at(deadline, async {
            loop {
                let claimed = hub
                    .store
                    .hub_messages(owner)
                    .unwrap()
                    .into_iter()
                    .filter(&is_observation)
                    .all(|m| m.turn_id.is_some());
                if claimed {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{}", wake_diagnostics(owner)));
        // Prove the woken Hub actually ran its turn and replied "ok".
        tokio::time::timeout_at(deadline, async {
            loop {
                let replied = hub
                    .store
                    .hub_messages(owner)
                    .unwrap()
                    .into_iter()
                    .any(|m| m.source == "agent" && m.text == "ok");
                if replied {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{}", wake_diagnostics(owner)));
        let messages = hub.store.hub_messages(owner).unwrap();
        assert!(
            messages.iter().all(is_expected_message),
            "{owner}: {messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|m| m.source == "agent" && m.text == "ok"),
            "{owner}: {messages:?}"
        );
        let observations: Vec<_> = messages.iter().filter(|m| is_observation(m)).collect();
        assert_eq!(observations.len(), 1, "{owner}: {messages:?}");
        assert!(observations[0].text.contains(slug), "{observations:?}");
        // The other project's Hub never sees this event, and is never woken by it.
        let other_messages = hub.store.hub_messages(other).unwrap();
        assert!(
            other_messages.iter().all(is_expected_message),
            "{other}: {other_messages:?}"
        );
        assert!(other_messages.iter().all(|m| !m.text.contains(slug)));
        assert_eq!(
            other_messages.iter().filter(|m| is_observation(m)).count(),
            1,
            "{other} has only its own event: {other_messages:?}"
        );
    }
    hub.close().await;
}

/// Item 2.2: the reviewed base and the authorized path scope come from the
/// persisted Run and its Ticket mandate. A caller that tries to widen either is
/// refused before anything is pushed, over HTTP and through the MCP tool.
#[tokio::test]
async fn pr_gate_refuses_a_caller_that_tries_to_widen_the_reviewed_scope() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, base_sha, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let pusher = Arc::new(MockPusher::new());
    let scm_state = Arc::new(MockScmState::default());
    hub.set_scm(Arc::new(MockScmClient {
        state: scm_state.clone(),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(pusher.clone());
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);
    let app = daemon_router(&hub);

    // Every one of these fields used to be a caller override.
    for body in [
        json!({"repo_slug": "org/repo", "branch": "feat/widen", "touched_paths": ["**"]}),
        json!({"repo_slug": "org/repo", "branch": "feat/widen", "base_sha": base_sha}),
        json!({"repo_slug": "org/repo", "branch": "feat/widen", "base_branch": "release"}),
        // An empty reviewed range is refused on its own.
        json!({"repo_slug": "org/repo", "branch": "feat/widen", "base_sha": head_sha}),
    ] {
        let res = app
            .clone()
            .oneshot(authed_post(&format!("/api/pr-gates/{run_id}/run"), body))
            .await
            .unwrap();
        assert!(res.status().is_client_error(), "{}", res.status());
    }

    // The tool refuses the same attempt, and the schema no longer offers them.
    let schema = tool_list(true);
    let gate_tool = schema
        .iter()
        .find(|t| t["name"] == "run_pr_gate")
        .expect("run_pr_gate tool");
    for field in ["base_sha", "base_branch", "touched_paths"] {
        assert!(
            gate_tool["parameters"]["properties"].get(field).is_none(),
            "{field} is not a caller choice"
        );
    }
    hub.store
        .hub_enqueue("hub", "req-widen", "widen scope")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({
                "run_id": run_id,
                "repo_slug": "org/repo",
                "branch": "feat/widen",
                "pr_title": "Widen",
                "touched_paths": ["**"]
            }),
        )
        .await,
        Err(Error::Policy)
    ));

    // Nothing was published, reviewed or merged, and no gate row was created.
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(pusher.base_checked.lock().unwrap().is_empty());
    assert!(scm_state.submitted_reviews.lock().unwrap().is_empty());
    assert!(scm_state.enabled_nodes.lock().unwrap().is_empty());
    assert!(hub.store.list_pr_gates().unwrap().is_empty());
    hub.close().await;
}

/// Item 2.1: a person may still accept a tip by hand, but that accept stores no
/// receipt, so it can never authorize review, push or auto-merge.
#[tokio::test]
async fn pr_gate_refuses_a_hand_accepted_tip_that_r1_never_receipted() {
    let (dir, hub, _rx) = test_hub().await;
    let (_verified_run, _base, _head) = setup_git_run_fixture(dir.path(), &hub);
    let run_id = "ra0000ad3";
    let tip = setup_unreceipted_run(dir.path(), &hub, run_id, 72);

    // The production path for a human decision: accept the mirror tip by hand.
    let accepted = hub
        .runs
        .resolve_seen(
            run_id,
            polyclave_core::runs::Resolution::Accept,
            "I read the diff and accept this by hand",
            Some(&tip),
        )
        .unwrap();
    assert_eq!(accepted.status, polyclave_proto::RunStatus::Done);
    assert_eq!(
        accepted.result_source,
        Some(polyclave_proto::ResultSource::User)
    );
    assert_eq!(accepted.result_sha.as_deref(), Some(tip.as_str()));
    let receipts: i64 = hub
        .store
        .read({
            let run_id = run_id.to_owned();
            move |db| {
                Ok(db.query_row(
                    "SELECT COUNT(*) FROM results WHERE run_id=?1 AND accepted=1",
                    [&run_id],
                    |r| r.get(0),
                )?)
            }
        })
        .unwrap();
    assert_eq!(receipts, 0, "a hand accept stores no receipt");

    // The gate's SHA source refuses it even though `result_sha` is set.
    assert!(verified_result_sha(&hub.runs, &accepted).is_err());

    let pusher = Arc::new(MockPusher::new());
    let scm_state = Arc::new(MockScmState::default());
    hub.set_scm(Arc::new(MockScmClient {
        state: scm_state.clone(),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(pusher.clone());
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);
    let app = daemon_router(&hub);
    let res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({"repo_slug": "org/repo", "branch": "feat/hand-accepted", "head_sha": tip}),
        ))
        .await
        .unwrap();
    assert!(res.status().is_client_error(), "{}", res.status());
    assert!(
        pusher.pushed.lock().unwrap().is_empty(),
        "nothing was pushed"
    );
    assert!(scm_state.submitted_reviews.lock().unwrap().is_empty());
    assert!(scm_state.enabled_nodes.lock().unwrap().is_empty());
    assert!(hub.store.list_pr_gates().unwrap().is_empty());
    hub.close().await;
}

#[tokio::test]
async fn host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile() {
    let (dir, hub, _rx) = test_hub().await;
    let fake_agy = dir.path().join(if cfg!(windows) {
        "fake-agy.cmd"
    } else {
        "fake-agy"
    });
    std::fs::write(&fake_agy, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_agy, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let missing_agy = dir.path().join("missing-agy");
    let host_missing = HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![
            (Vendor::Agy, missing_agy),
            (Vendor::Dsh, dir.path().join("missing-dsh")),
        ],
    };
    let host_with_agy = HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![
            (Vendor::Agy, fake_agy),
            (Vendor::Dsh, dir.path().join("missing-dsh")),
        ],
    };
    let spec = |vendor| ReviewerSpec {
        reasoning_effort: None,
        vendor,
        model: "m1".into(),
    };
    // Without an API profile or a resolvable CLI, Agy and Dsh refuse; when `agy`
    // resolves, Agy is available while Dsh (its CLI override is missing) still refuses.
    for vendor in [Vendor::Agy, Vendor::Dsh] {
        assert!(matches!(
            host_missing.check_available(&spec(vendor)),
            Err(Error::Credential)
        ));
    }
    host_with_agy.check_available(&spec(Vendor::Agy)).unwrap();
    assert!(matches!(
        host_with_agy.check_available(&spec(Vendor::Dsh)),
        Err(Error::Credential)
    ));
    // A configured API profile for Agy also makes an Agy reviewer available.
    hub.store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                 VALUES('agy-review','Agy','openai_compat','https://generativelanguage.googleapis.com/v1beta/openai','agy-account','[\"m1\"]','now');",
            )?;
            Ok(())
        })
        .unwrap();
    host_missing.check_available(&spec(Vendor::Agy)).unwrap();
    assert!(host_missing.check_available(&spec(Vendor::Dsh)).is_err());

    // When a `dsh` executable resolves, Dsh becomes available as a one-shot CLI reviewer.
    let fake_dsh = dir.path().join(if cfg!(windows) {
        "fake-dsh.cmd"
    } else {
        "fake-dsh"
    });
    let script = if cfg!(windows) {
        "@echo off\r\n"
    } else {
        "#!/bin/sh\nexit 0\n"
    };
    std::fs::write(&fake_dsh, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let host_with_dsh = host_missing.with_cli_override(Vendor::Dsh, fake_dsh);
    host_with_dsh.check_available(&spec(Vendor::Dsh)).unwrap();
    hub.close().await;
}

#[tokio::test]
async fn councils_routes_enforce_blind_projection_and_reveal_after_resolve() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.set_council_participants(vec![
        CouncilParticipant {
            reasoning_effort: None,
            vendor: Vendor::Codex,
            model: "gpt-5.3-codex".into(),
            provider: Arc::new(MockCouncilProvider {
                summary: "Alpha architecture".into(),
                vendor_leak_check: "Beta architecture".into(),
            }),
        },
        CouncilParticipant {
            reasoning_effort: None,
            vendor: Vendor::Claude,
            model: "claude-sonnet-4-6".into(),
            provider: Arc::new(MockCouncilProvider {
                summary: "Beta architecture".into(),
                vendor_leak_check: "Alpha architecture".into(),
            }),
        },
    ]);
    let app = daemon_router(&hub);

    // Auth check on new endpoint
    let unauth = app
        .clone()
        .oneshot(
            Request::get("/api/councils")
                .header("host", "127.0.0.1:4310")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let created = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "level": "direction",
                "prompt": "Choose architecture"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&created.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["status"], "awaiting_user");
    assert_eq!(body["proposals"].as_array().unwrap().len(), 2);
    for p in body["proposals"].as_array().unwrap() {
        assert!(p["label"].as_str().unwrap().starts_with("方案"));
        assert!(p["vendor"].is_null());
        assert!(p["model"].is_null());
    }
    let council_id = body["id"].as_str().unwrap().to_owned();
    let chosen_label = body["proposals"][0]["label"].as_str().unwrap().to_owned();

    // Direction-level council never auto-starts dev
    assert!(hub.runs.list().unwrap().is_empty());

    // GET /api/councils preserves blind stripping
    let listed = app
        .clone()
        .oneshot(authed_get("/api/councils"))
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    let list_body: Value =
        serde_json::from_slice(&listed.into_body().collect().await.unwrap().to_bytes()).unwrap();
    for p in list_body[0]["proposals"].as_array().unwrap() {
        assert!(p["vendor"].is_null());
        assert!(p["model"].is_null());
    }

    // POST /api/councils/{id}/resolve reveals vendor & model
    let resolved = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/councils/{council_id}/resolve"),
            json!({
                "chosen_label": chosen_label,
                "decision_note": "approved"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resolved.status(), StatusCode::OK);
    let resolved_body: Value =
        serde_json::from_slice(&resolved.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(resolved_body["status"], "decided");
    for p in resolved_body["proposals"].as_array().unwrap() {
        assert!(p["vendor"].is_string());
        assert!(p["model"].is_string());
    }

    hub.close().await;
}

#[tokio::test]
async fn pr_gate_routes_run_gate_and_expose_reviews_scope_and_auto_merge() {
    let (dir, hub, _rx) = test_hub().await;
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            3,
            polyclave_proto::ScmPolicy::Strict,
        )
        .unwrap();
    let (run_id, _base, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let scm_state = Arc::new(MockScmState::default());
    let scm = Arc::new(MockScmClient {
        state: scm_state.clone(),
        polled: None,
    });
    let pusher = Arc::new(MockPusher::new());
    hub.set_scm(scm);
    // A real PR reports the head the gate pushed; the approval compares it.
    *scm_state.head_sha.lock().unwrap() = Some(head_sha.clone());
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(pusher.clone());
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({
                "repo_slug": "org/repo",
                "branch": "feat/gate-1",
                "pr_title": "Add v2"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let admitted: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(admitted["status"], "pending");
    let gate_id = admitted["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    let gate = serde_json::to_value(hub.store.pr_gate(&gate_id).unwrap()).unwrap();
    // Heterogeneous approval is not a human approval: the gate waits, and nothing
    // is armed or sent to GitHub.
    assert_eq!(gate["status"], "awaiting_human_approval");
    assert_eq!(gate["auto_merge_armed"], false);
    assert!(scm_state.enabled_nodes.lock().unwrap().is_empty());
    assert_eq!(gate["pr_number"], 42);
    assert_eq!(gate["reviews"].as_array().unwrap().len(), 1);
    assert_eq!(gate["reviews"][0]["reviewed_sha"], head_sha);
    assert!(gate["scope_violations"].as_array().unwrap().is_empty());
    // The exact-SHA diff the card shows: the range the reviewer read, from the
    // mirror, with truncation reported rather than hidden.
    let diff_res = app
        .clone()
        .oneshot(authed_get(&format!("/api/pr-gates/{gate_id}/diff")))
        .await
        .unwrap();
    assert_eq!(diff_res.status(), StatusCode::OK);
    let diff: Value =
        serde_json::from_slice(&diff_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(diff["head_sha"], head_sha.as_str());
    assert_eq!(diff["truncated"], false);
    assert!(
        diff["text"]
            .as_str()
            .is_some_and(|t| t.contains("src/lib.rs")),
        "{diff}"
    );

    // A stale SHA is refused without arming anything.
    let stale = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({"expected_sha": "0".repeat(40)}),
        ))
        .await
        .unwrap();
    assert!(stale.status().is_client_error(), "{}", stale.status());
    assert!(scm_state.enabled_nodes.lock().unwrap().is_empty());
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // A person approving exactly this SHA is what arms it.
    let approved = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({"expected_sha": head_sha}),
        ))
        .await
        .unwrap();
    assert_eq!(approved.status(), StatusCode::OK);
    let approved: Value =
        serde_json::from_slice(&approved.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(approved["status"], "auto_merge_armed");
    assert_eq!(approved["auto_merge_armed"], true);
    assert_eq!(
        scm_state.enabled_nodes.lock().unwrap().as_slice(),
        &[("PR_node_42".to_owned(), head_sha.clone())]
    );
    let list_res = app
        .clone()
        .oneshot(authed_get("/api/pr-gates"))
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let list_body: Value =
        serde_json::from_slice(&list_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(list_body.as_array().unwrap().len(), 1);

    let detail_res = app
        .oneshot(authed_get(&format!("/api/pr-gates/{gate_id}")))
        .await
        .unwrap();
    assert_eq!(detail_res.status(), StatusCode::OK);
    let detail_body: Value =
        serde_json::from_slice(&detail_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(detail_body["id"], gate_id);
    assert_eq!(detail_body["auto_merge_armed"], true);
    assert_eq!(scm_state.enabled_nodes.lock().unwrap().len(), 1);
    assert_eq!(pusher.pushed.lock().unwrap().len(), 1);

    hub.close().await;
}

#[tokio::test]
async fn pause_and_resume_routes_handle_missing_token_revoke_armed_prs_and_block_with_409() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _base, _head) = setup_git_run_fixture(dir.path(), &hub);
    let app = daemon_router(&hub);

    // 1. Initially unpaused
    let initial = app.clone().oneshot(authed_get("/api/pause")).await.unwrap();
    assert_eq!(initial.status(), StatusCode::OK);
    let initial_body: Value =
        serde_json::from_slice(&initial.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(initial_body["paused"], false);

    // 2. Pause without GitHub token still persists pause and returns state cleanly
    let paused_no_tok = app
        .clone()
        .oneshot(authed_post("/api/pause", json!({ "reason": "incident" })))
        .await
        .unwrap();
    assert_eq!(paused_no_tok.status(), StatusCode::OK);
    let paused_body: Value = serde_json::from_slice(
        &paused_no_tok
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(paused_body["paused"], true);
    assert_eq!(paused_body["reason"], "incident");

    // 3. While paused, Run create, Run retry, Council start, and PR Gate run all return 409 Conflict
    let run_create = app
        .clone()
        .oneshot(authed_post(
            "/api/runs",
            json!({
                "hub_session_id": "hub",
                "request_id": "blocked-req",
                "vendor": "codex",
                "model": null,
                "repo_cwd": dir.path().join("repo"),
                "instructions": "should fail",
                "base_branch": "main",
                "ticket_id": null
            }),
        ))
        .await
        .unwrap();
    assert_eq!(run_create.status(), StatusCode::CONFLICT);
    let err_run: Value =
        serde_json::from_slice(&run_create.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(err_run["code"], "paused");

    let run_retry = app
        .clone()
        .oneshot(authed_post(&format!("/api/runs/{run_id}/retry"), json!({})))
        .await
        .unwrap();
    assert_eq!(run_retry.status(), StatusCode::CONFLICT);

    let council_blocked = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({ "hub_session_id": "hub", "prompt": "blocked" }),
        ))
        .await
        .unwrap();
    assert_eq!(council_blocked.status(), StatusCode::CONFLICT);

    let gate_blocked = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({ "repo_slug": "org/repo", "branch": "b" }),
        ))
        .await
        .unwrap();
    assert_eq!(gate_blocked.status(), StatusCode::CONFLICT);

    // 4. Resume clears pause
    let resumed = app
        .clone()
        .oneshot(authed_post("/api/resume", json!({})))
        .await
        .unwrap();
    assert_eq!(resumed.status(), StatusCode::OK);
    let resumed_body: Value =
        serde_json::from_slice(&resumed.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(resumed_body["paused"], false);

    // 5. Pause with SCM client revokes auto_merge_armed PRs
    let scm_state = Arc::new(MockScmState::default());
    hub.set_scm(Arc::new(MockScmClient {
        state: scm_state.clone(),
        polled: None,
    }));
    let gate = hub
        .store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id,
            repo_slug: "org/repo".into(),
            branch: "feat/armed".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec!["src/**".into()],
        })
        .unwrap();
    hub.store
        .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.arm_auto_merge(&gate.id, "head").unwrap().unwrap();

    let paused_with_scm = app
        .oneshot(authed_post(
            "/api/pause",
            json!({ "reason": "revoke check" }),
        ))
        .await
        .unwrap();
    assert_eq!(paused_with_scm.status(), StatusCode::OK);
    assert_eq!(
        scm_state.disabled_nodes.lock().unwrap().as_slice(),
        &["PR_node_42".to_owned()]
    );
    let after = hub.store.pr_gate(&gate.id).unwrap();
    assert!(!after.auto_merge_armed);
    assert_eq!(after.status, polyclave_proto::PrGateStatus::Paused);

    hub.close().await;
}

#[tokio::test]
async fn pr_gate_http_reports_same_vendor_refusal() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(Arc::new(MockPusher::new()));
    hub.set_default_reviewers(vec![ReviewerSpec {
        vendor: Vendor::Codex,
        model: "default".into(),
        reasoning_effort: None,
    }]);
    let response = daemon_router(&hub)
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({"repo_slug":"org/repo", "branch":"feat/vendor-http", "pr_title":"Vendor"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body)
        .contains("author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats"));
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_mcp_reports_same_vendor_refusal_as_tool_error() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(Arc::new(MockPusher::new()));
    hub.set_default_reviewers(vec![ReviewerSpec {
        vendor: Vendor::Codex,
        model: "default".into(),
        reasoning_effort: None,
    }]);
    hub.store
        .hub_enqueue("hub", "req-vendor-mcp", "run gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let request = Request::post("/mcp")
        .header("authorization", format!("Bearer {}", claim.turn_credential()))
        .header("content-type", "application/json")
        .body(Body::from(json!({"jsonrpc":"2.0", "id":1, "method":"tools/call", "params":{
            "name":"run_pr_gate", "arguments":{"run_id":run_id, "repo_slug":"org/repo", "branch":"feat/vendor-mcp", "pr_title":"Vendor"}
        }}).to_string())).unwrap();
    let app = Router::new()
        .route("/mcp", axum::routing::post(super::http::mcp))
        .with_state(hub.clone());
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["result"]["isError"], true);
    assert_eq!(
        body["result"]["content"][0]["text"],
        "author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats"
    );
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_tool_reports_same_vendor_refusal() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(Arc::new(MockPusher::new()));
    hub.set_default_reviewers(vec![ReviewerSpec {
        vendor: Vendor::Codex,
        model: "default".into(),
        reasoning_effort: None,
    }]);
    hub.store
        .hub_enqueue("hub", "req-vendor", "run gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let err = hub.call_tool(&scope, "run_pr_gate", json!({
        "run_id": run_id, "repo_slug":"org/repo", "branch":"feat/vendor-tool", "pr_title":"Vendor"
    })).await.unwrap_err();
    assert!(matches!(err, Error::ReviewerVendor(_)));
    assert_eq!(
        err.to_string(),
        "author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats"
    );
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_tool_uses_suggested_reviewer_when_unconfigured() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(Arc::new(MockPusher::new()));
    let run = hub.runs.get(&run_id).unwrap();
    let suggestion = hub
        .pr_gate_defaults(&run, hub.store.get_review_policy().unwrap().scm_policy)
        .ok()
        .unwrap()
        .reviewer;
    hub.store
        .hub_enqueue("hub", "req-fallback", "run gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let gate = hub.call_tool(&scope, "run_pr_gate", json!({"run_id":run_id, "repo_slug":"org/repo", "branch":"feat/fallback", "pr_title":"Fallback"})).await.unwrap();
    let id = gate["id"].as_str().unwrap();
    hub.wait_pr_gate(id).await;
    let gate = hub.store.pr_gate(id).unwrap();
    assert_eq!(gate.reviews.len(), 1);
    assert_eq!(gate.reviews[0].reviewer_vendor, suggestion.vendor);
    assert_eq!(gate.reviews[0].reviewer_model, suggestion.model);
    assert_eq!(suggestion.vendor, Vendor::Claude);
    assert_eq!(suggestion.reasoning_effort, None);
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_mcp_reports_unverified_result_reason() {
    let (dir, hub, _rx) = test_hub().await;
    setup_git_run_fixture(dir.path(), &hub);
    setup_unreceipted_run(dir.path(), &hub, "ra0000ad3", 99);
    hub.store
        .hub_enqueue("hub", "req-unverified-mcp", "run gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let request = Request::post("/mcp")
        .header("authorization", format!("Bearer {}", claim.turn_credential()))
        .header("content-type", "application/json")
        .body(Body::from(json!({"jsonrpc":"2.0", "id":1, "method":"tools/call", "params":{
            "name":"run_pr_gate", "arguments":{"run_id":"ra0000ad3", "repo_slug":"org/repo", "branch":"feat/unverified", "pr_title":"Unverified"}
        }}).to_string())).unwrap();
    let app = Router::new()
        .route("/mcp", axum::routing::post(super::http::mcp))
        .with_state(hub.clone());
    let response = app.oneshot(request).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["result"]["isError"], true);
    assert!(body["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("run has no R1-verified result_sha"));
    hub.close().await;
}

#[tokio::test]
async fn hub_tools_start_council_and_run_pr_gate_enforce_schema_pause_and_direction_invariant() {
    let (dir, hub, _rx) = test_hub().await;
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            3,
            polyclave_proto::ScmPolicy::Strict,
        )
        .unwrap();
    let tools = tool_list(true);
    assert!(tools.iter().any(|t| t["name"] == "start_council"));
    assert!(tools.iter().any(|t| t["name"] == "run_pr_gate"));
    let manager_tools = tool_list(false);
    assert!(!manager_tools.iter().any(|t| t["name"] == "start_council"));
    assert!(!manager_tools.iter().any(|t| t["name"] == "run_pr_gate"));

    let (run_id, _base, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    hub.set_council_participants(vec![CouncilParticipant {
        reasoning_effort: None,
        vendor: Vendor::Codex,
        model: "gpt-5".into(),
        provider: Arc::new(MockCouncilProvider {
            summary: "Tool plan".into(),
            vendor_leak_check: "never".into(),
        }),
    }]);
    let scm_state = Arc::new(MockScmState::default());
    hub.set_scm(Arc::new(MockScmClient {
        state: scm_state.clone(),
        polled: None,
    }));
    hub.set_reviewer(Arc::new(MockReviewer));
    hub.set_pusher(Arc::new(MockPusher::new()));
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);
    // A real PR reports the head the gate pushed; the approval compares it.
    *scm_state.head_sha.lock().unwrap() = Some(head_sha.clone());

    hub.store
        .hub_enqueue("hub", "req-tools", "run tools")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);

    // start_council via tool keeps direction awaiting_user and never auto-dispatches dev
    let council_val = hub
        .call_tool(
            &scope,
            "start_council",
            json!({
                "prompt": "Evaluate design",
                "level": "direction"
            }),
        )
        .await
        .unwrap();
    assert_eq!(council_val["status"], "awaiting_user");
    assert!(council_val["proposals"][0]["vendor"].is_null());
    assert_eq!(hub.runs.list().unwrap().len(), 1); // only the pre-seeded r-gate-1

    // run_pr_gate via tool admits immediately and completes asynchronously
    let admitted_val = hub
        .call_tool(
            &scope,
            "run_pr_gate",
            json!({
                "run_id": run_id,
                "repo_slug": "org/repo",
                "branch": "feat/tool",
                "pr_title": "Tool PR"
            }),
        )
        .await
        .unwrap();
    assert_eq!(admitted_val["status"], "pending");
    let gate_id = admitted_val["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    let gate_val = serde_json::to_value(hub.store.pr_gate(&gate_id).unwrap()).unwrap();
    // Reviewers approved; a person has not, so nothing is armed yet.
    assert_eq!(gate_val["status"], "awaiting_human_approval");
    assert_eq!(gate_val["auto_merge_armed"], false);
    let approved = hub
        .approve_pr_gate(
            gate_val["id"].as_str().unwrap(),
            gate_val["head_sha"].as_str().unwrap(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        approved.status,
        polyclave_proto::PrGateStatus::AutoMergeArmed
    );
    assert!(approved.auto_merge_armed);

    // Global Pause blocks dispatch_task, start_council, and run_pr_gate tools
    hub.store.set_pause(true, Some("paused".into())).unwrap();
    assert!(matches!(
        hub.call_tool(
            &scope,
            "dispatch_task",
            json!({
                "ticket_id": "t-gate",
                "hub_session_id": "hub",
                "request_id": "paused-dispatch",
                "vendor": "codex",
                "repo_cwd": claim.repo,
                "base_branch": "main",
                "instructions": "must refuse"
            })
        )
        .await,
        Err(Error::Policy)
    ));
    assert!(matches!(
        hub.call_tool(&scope, "start_council", json!({ "prompt": "must refuse" }))
            .await,
        Err(Error::Policy)
    ));
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({
                "run_id": run_id,
                "repo_slug": "org/repo",
                "branch": "feat/paused",
                "pr_title": "Must refuse"
            })
        )
        .await,
        Err(Error::Policy)
    ));

    hub.close().await;
}

#[tokio::test]
async fn observer_starts_with_only_bot_credential() {
    let (_dir, hub, _rx) = test_hub().await;
    let client = github_client_from_credentials("bot-token".into(), None).unwrap();
    hub.start_scm_observer(Arc::new(client), Duration::from_secs(60))
        .await;
    assert!(hub.scm().is_some());
    assert!(hub.lifecycle.observer.lock().await.is_some());
    hub.close().await;
}

#[tokio::test]
async fn scm_observer_starts_polls_and_stops_cleanly_on_hub_close() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _base, _head) = setup_git_run_fixture(dir.path(), &hub);
    let gate = hub
        .store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id,
            repo_slug: "org/repo".into(),
            branch: "feat/obs".into(),
            base_sha: "base".into(),
            head_sha: "sha_observed".into(),
            touched_paths: vec!["src/**".into()],
        })
        .unwrap();
    hub.store
        .record_pr_opened(&gate.id, 77, "https://github.com/org/repo/pull/77")
        .unwrap();

    let polled = Arc::new(Notify::new());
    let polled_wait = polled.notified();
    let scm = Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: Some(polled.clone()),
    });

    hub.start_scm_observer(scm, Duration::from_secs(60)).await;
    tokio::time::timeout(Duration::from_secs(2), polled_wait)
        .await
        .expect("SCM Observer should poll immediately on startup");

    // Must cancel and exit promptly without waiting for the 60s poll interval
    tokio::time::timeout(Duration::from_secs(2), hub.close())
        .await
        .expect("hub.close() should gracefully cancel SCM Observer without hanging");
    assert!(hub.lifecycle.observer.lock().await.is_none());
}

#[tokio::test]
async fn stage3_pairing_dual_identity_auth_revocation_mesh_and_private_notifications() {
    use axum::body::to_bytes;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store.clone())),
    );

    // 1. Create a 10-minute one-time pairing ticket with loopback capability token.
    // The link names the origin the phone opens, which is what Item 3.2 changed:
    // a `polyclave://` URI has no handler on a phone browser.
    hub.set_pairing_origin(Some("https://polyclave.tailnet.ts.net".into()));
    let req = Request::builder()
        .method("POST")
        .uri("/api/pairing/tickets")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({"client_kind":"ios","device_label":"Dust iPhone"}).to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    let secret = body["secret"].as_str().unwrap().to_owned();
    assert_eq!(
        body["qr_uri"],
        json!(format!("https://polyclave.tailnet.ts.net/#pair={secret}"))
    );

    // 2. Exchange the ticket for a device bearer token bound to a Tailscale identity.
    let ex_req = Request::builder()
        .method("POST")
        .uri("/api/pairing/exchange")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({"secret": secret}).to_string(),
        ))
        .unwrap();
    let ex_resp = app.clone().oneshot(ex_req).await.unwrap();
    assert_eq!(ex_resp.status(), StatusCode::OK);
    let ex_body: Value =
        serde_json::from_slice(&to_bytes(ex_resp.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    let device_id = ex_body["device"]["id"].as_str().unwrap().to_owned();
    let device_token = ex_body["token"].as_str().unwrap().to_owned();

    // 3. Dual-identity remote request succeeds with matching Tailscale-User-Login,
    //    and fails with mismatched identity.
    let ok_remote = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(ok_remote).await.unwrap().status(),
        StatusCode::OK
    );

    let bad_remote = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "attacker@tailnet")
        .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(bad_remote).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // 4. Revoke device and confirm immediate 401.
    let rev_req = Request::builder()
        .method("POST")
        .uri(format!("/api/devices/{device_id}/revoke"))
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(rev_req).await.unwrap().status(),
        StatusCode::OK
    );

    let post_rev = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(post_rev).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // 5. Reject public notification endpoint; accept local mock ntfy + test delivery.
    let pub_ch = Request::builder()
        .method("POST")
        .uri("/api/notifications/channels")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({
                "kind":"ntfy","label":"Public","endpoint":"https://ntfy.sh","topic":"poly"
            })
            .to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(pub_ch).await.unwrap().status(),
        StatusCode::CONFLICT
    );

    let ntfy_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ntfy_addr = ntfy_listener.local_addr().unwrap();
    let ntfy_srv = tokio::spawn(async move {
        axum::serve(
            ntfy_listener,
            axum::Router::new().route("/poly", axum::routing::post(|| async { "ok" })),
        )
        .await
        .unwrap();
    });

    let priv_ch = Request::builder()
        .method("POST")
        .uri("/api/notifications/channels")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({
                "kind":"ntfy","label":"Local ntfy","endpoint":format!("http://{ntfy_addr}"),"topic":"poly"
            })
            .to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(priv_ch).await.unwrap().status(),
        StatusCode::OK
    );

    let test_req = Request::builder()
        .method("POST")
        .uri("/api/notifications/test")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .body(axum::body::Body::empty())
        .unwrap();
    let test_resp = app.clone().oneshot(test_req).await.unwrap();
    assert_eq!(test_resp.status(), StatusCode::OK);
    let test_body: Value =
        serde_json::from_slice(&to_bytes(test_resp.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(test_body["delivered"], 1);
    ntfy_srv.abort();
    hub.close().await;
}

#[tokio::test]
async fn stage4_cua_reclaim_evolution_skills_and_opt_in_community_routes() {
    use axum::body::to_bytes;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store)),
    );

    let post_json = |uri: &str, body: Value| {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::HOST, "127.0.0.1:4310")
            .header(header::AUTHORIZATION, "Bearer cap-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    };

    // Community draft refused when opt_in=false, succeeds when opt_in=true.
    let get_draft = Request::builder()
        .method("GET")
        .uri("/api/community/draft")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(get_draft).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        app.clone()
            .oneshot(post_json("/api/community/opt-in", json!({"opt_in": true})))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let get_draft_ok = Request::builder()
        .method("GET")
        .uri("/api/community/draft")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(get_draft_ok).await.unwrap().status(),
        StatusCode::OK
    );

    // Distill + Teach-Once skill sync.
    let dist_resp = app
        .clone()
        .oneshot(post_json("/api/evolution/distill", json!({})))
        .await
        .unwrap();
    assert_eq!(dist_resp.status(), StatusCode::OK);
    let skill_resp = app
        .clone()
        .oneshot(post_json(
            "/api/skills",
            json!({
                "name":"smoke-check",
                "description":"Run workspace check",
                "body_md":"# Smoke\ncargo test",
                "synced_vendors":["codex","dsh"]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(skill_resp.status(), StatusCode::OK);
    let skill_val: Value =
        serde_json::from_slice(&to_bytes(skill_resp.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(skill_val["version"], 1);
    assert!(hub
        .state
        .join("isolated-homes/codex/skills/smoke-check/SKILL.md")
        .is_file());
    hub.close().await;
}

#[tokio::test]
async fn notification_dispatcher_delivers_metadata_only_for_attention_changes() {
    use axum::{routing::post, Json, Router};
    use polyclave_hub::notify::{
        dispatch_pending_notifications, HttpPrivateNotifier, NotificationMetadata,
    };
    use polyclave_proto::{ChangeTopic, NotificationChannelKind};
    use std::sync::{Arc, Mutex};

    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let seen = Arc::new(Mutex::new(Vec::<NotificationMetadata>::new()));
    let seen_c = seen.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route(
                "/poly",
                post(move |Json(m): Json<NotificationMetadata>| {
                    let s = seen_c.clone();
                    async move {
                        s.lock().unwrap().push(m);
                        "ok"
                    }
                }),
            ),
        )
        .await
        .unwrap();
    });

    store
        .upsert_notification_channel(polyclave_store::stage3::NewNotificationChannel {
            id: None,
            kind: NotificationChannelKind::Ntfy,
            label: "Local ntfy".into(),
            endpoint: format!("http://{addr}"),
            topic: "poly".into(),
            enabled: true,
        })
        .unwrap();

    store
        .write(|db| {
            Store::append_change(
                db,
                ChangeTopic::Council,
                "c123",
                &json!({"status": "awaiting_user", "prompt": "sensitive code"}),
            )
        })
        .unwrap();

    let notifier = HttpPrivateNotifier::new().unwrap();
    let (_cursor, delivered) = dispatch_pending_notifications(&store, &notifier, 0)
        .await
        .unwrap();
    assert_eq!(delivered, 1);
    {
        let captured = seen.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].topic, "council");
        assert_eq!(captured[0].entity_id, "c123");
        assert_eq!(captured[0].title, "Council awaiting decision");
    }

    srv.abort();
    hub.close().await;
}

#[tokio::test]
async fn mesh_heartbeat_probe_and_attenuated_remote_dispatch_work_end_to_end() {
    use polyclave_proto::MeshNodeStatus;
    use polyclave_store::stage3::NewMeshNode;

    let shared_key = b"0123456789abcdef0123456789abcdef".to_vec();
    let (_p_dir, primary, _rx1) = test_hub().await;
    primary.set_mesh_key(shared_key.clone());

    let (_r_dir, remote, _rx2) = test_hub().await;
    remote.set_mesh_key(shared_key);
    remote
        .store
        .upsert_mesh_node(NewMeshNode {
            id: "node-win".into(),
            name: "Win Box".into(),
            endpoint: "http://127.0.0.1:1".into(),
            os_family: "windows".into(),
            allowed_repos: vec!["repo".into()],
            allowed_actions: vec!["ping".into()],
            status: MeshNodeStatus::Online,
        })
        .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let remote_app = axum::Router::new().nest("/mesh", crate::hub_api::mesh_router(remote.clone()));
    let srv = tokio::spawn(async move {
        axum::serve(listener, remote_app).await.unwrap();
    });

    // Register remote node as initially offline on primary, then probe to Online.
    primary
        .store
        .upsert_mesh_node(NewMeshNode {
            id: "node-win".into(),
            name: "Win Box".into(),
            endpoint: format!("http://{addr}"),
            os_family: "windows".into(),
            allowed_repos: vec!["repo".into()],
            allowed_actions: vec!["ping".into()],
            status: MeshNodeStatus::Offline,
        })
        .unwrap();
    assert_eq!(primary.probe_mesh_nodes_once().await, 1);
    assert_eq!(
        primary.store.get_mesh_node("node-win").unwrap().status,
        MeshNodeStatus::Online
    );

    // Hub dispatch_remote succeeds for allowlisted action and rejects unpermitted action.
    let scope = ToolScope::new(1, "s1", "hub", "repo");
    let res = primary
        .call_tool(
            &scope,
            "dispatch_remote",
            json!({"node_id": "node-win", "action": "ping", "instructions": ""}),
        )
        .await
        .unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["node_id"], "node-win");

    assert!(primary
        .call_tool(
            &scope,
            "dispatch_remote",
            json!({"node_id": "node-win", "action": "shell_exec", "instructions": "id"}),
        )
        .await
        .is_err());

    // Once remote peer stops, next heartbeat probe marks it Offline.
    srv.abort();
    let _ = primary.probe_mesh_nodes_once().await;
    assert_eq!(
        primary.store.get_mesh_node("node-win").unwrap().status,
        MeshNodeStatus::Offline
    );

    remote.close().await;
    primary.close().await;
}

#[tokio::test]
async fn community_submit_route_and_applied_evolution_system_prompt_work() {
    use axum::http::{header, Request, StatusCode};
    use polyclave_proto::EvolutionStatus;
    use tower::ServiceExt;

    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    store.write(|db| {
        db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('evo-profile','Evo','codex_cli','[]','2000'); INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('evo-hub','Hub','hub','/repo','evo-profile','default','2000'); INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('evo-ticket','evo-hub','/repo','T','{}','explicit_user','active','2000','2000');")?;
        for i in 0..10 {
            let id = format!("evo-{i}");
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES(?1,'Worker','worker','/repo','evo-profile','default','2000')", [&id])?;
            db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES(?1,'evo-ticket','evo-hub',?1,?1,'/repo','codex','do','/mirror','main','sha','failed','2000','2000')", [&id])?;
        }
        Ok(())
    }).unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store.clone())),
    );

    // Community submit rejects when opt_in=false or confirmed=false.
    let submit_req = Request::builder()
        .method("POST")
        .uri("/api/community/submit")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, "Bearer cap-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({"title":"Learning","body":"Body","confirmed":true}).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(submit_req).await.unwrap().status(),
        StatusCode::CONFLICT
    );

    // Applied evolution guidance is injected into Hub system prompt and removed on rollback.
    let created = polyclave_hub::evolution::distill_local_suggestions(&store).unwrap();
    assert!(!created.is_empty());
    let id = created[0].id.clone();
    store
        .set_evolution_status(&id, EvolutionStatus::Applied)
        .unwrap();
    let prompt_with_evo = crate::hub_api::build_system_prompt(&store);
    assert!(prompt_with_evo.contains("<applied_evolution_guidance>"));
    assert!(prompt_with_evo.contains(&created[0].title));

    store
        .set_evolution_status(&id, EvolutionStatus::RolledBack)
        .unwrap();
    let prompt_rolled = crate::hub_api::build_system_prompt(&store);
    assert!(!prompt_rolled.contains("<applied_evolution_guidance>"));

    hub.close().await;
}

/// Builds a Hub whose runner launches `codex` from a fake CLI fixture. The
/// supervisor stays offline, so a scheduled Worker ends without any real agent.
async fn mesh_worker_hub(dir: &FsPath) -> Hub {
    let fake_codex = dir.join(if cfg!(windows) {
        "fake-codex.cmd"
    } else {
        "fake-codex"
    });
    let script = if cfg!(windows) {
        "@echo off\r\nexit /b 0\r\n"
    } else {
        "#!/bin/sh\nexit 0\n"
    };
    std::fs::write(&fake_codex, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_codex, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let store = Store::open(dir.join("hub.db")).unwrap();
    let runs = RunManager::new(store.clone(), Arc::new(MirrorManager::new(dir).unwrap()));
    let runner = TurnRunner::new(
        runs.clone(),
        dir,
        "mesh-remote-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: fake_codex,
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _) = broadcast::channel(64);
    Hub::new(
        store,
        runs,
        runner,
        "mesh-remote-host".into(),
        dir.to_path_buf(),
        stream,
    )
    .await
    .unwrap()
}

/// A committed `main` branch the mirror can admit as a Run baseline.
fn mesh_git_repo(path: &FsPath) -> String {
    std::fs::create_dir_all(path).unwrap();
    let repo = polyclave_os::canonical_real_path(path).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::write(repo.join("README.md"), "mesh fixture\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "initial"]);
    repo.to_str().unwrap().to_owned()
}

fn mesh_node(id: &str, endpoint: String, repos: &[&str]) -> polyclave_store::stage3::NewMeshNode {
    polyclave_store::stage3::NewMeshNode {
        id: id.into(),
        name: "Win Box".into(),
        endpoint,
        os_family: "windows".into(),
        allowed_repos: repos.iter().map(|r| (*r).to_owned()).collect(),
        allowed_actions: vec!["worker_run".into(), "run_status".into()],
        status: polyclave_proto::MeshNodeStatus::Online,
    }
}

async fn post_mesh_dispatch(hub: &Hub, body: Value) -> (StatusCode, Value) {
    let res = crate::hub_api::mesh_router(hub.clone())
        .oneshot(
            Request::post("/dispatch")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn mesh_worker_run_rejects_unauthorized_and_cross_repository_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let remote = mesh_worker_hub(dir.path()).await;
    remote.set_mesh_key(b"0123456789abcdef0123456789abcdef".to_vec());
    let repo_a = mesh_git_repo(&dir.path().join("repo-a"));
    let repo_b = mesh_git_repo(&dir.path().join("repo-b"));
    remote
        .store
        .upsert_mesh_node(mesh_node(
            "node-win",
            "http://127.0.0.1:1".into(),
            &[&repo_a, &repo_b],
        ))
        .unwrap();
    let policy = remote.mesh_policy();
    let scope = |repos: Vec<String>, actions: &[&str]| polyclave_mesh::MeshScope {
        node_id: "node-win".into(),
        allowed_repos: repos,
        allowed_actions: actions.iter().map(|a| (*a).to_owned()).collect(),
        expires_at_epoch: polyclave_mesh::current_epoch_secs() + 120,
    };
    let request = |repo: &str, action: &str, token: &polyclave_mesh::AttenuatedToken| {
        let mut req =
            polyclave_mesh::RemoteDispatchRequest::new(repo, action, "do it", token.clone());
        req.request_id = Some("req-denied".into());
        json!(req)
    };

    // A token that only grants run_status cannot start a Worker.
    let status_only = policy
        .issue(scope(vec![repo_a.clone()], &["run_status"]))
        .unwrap();
    let (code, _) = post_mesh_dispatch(&remote, request(&repo_a, "worker_run", &status_only)).await;
    assert_eq!(code, StatusCode::FORBIDDEN);

    // A token attenuated down to repo-b cannot start a Worker in repo-a, even though
    // the node itself allows both repositories.
    let parent = policy
        .issue(scope(
            vec![repo_a.clone(), repo_b.clone()],
            &["worker_run", "run_status"],
        ))
        .unwrap();
    let only_b = policy
        .attenuate(
            &parent,
            scope(vec![repo_b.clone()], &["worker_run", "run_status"]),
        )
        .unwrap();
    let (code, _) = post_mesh_dispatch(&remote, request(&repo_a, "worker_run", &only_b)).await;
    assert_eq!(code, StatusCode::FORBIDDEN);

    // A token signed with another root key is rejected.
    let foreign = polyclave_mesh::MeshPolicy::new(b"ffffffffffffffffffffffffffffffff".to_vec())
        .unwrap()
        .issue(scope(vec![repo_a.clone()], &["worker_run"]))
        .unwrap();
    let (code, _) = post_mesh_dispatch(&remote, request(&repo_a, "worker_run", &foreign)).await;
    assert_eq!(code, StatusCode::FORBIDDEN);

    // Nothing was admitted by any rejected request.
    assert!(remote.runs.list().unwrap().is_empty());

    // Global Pause answers 409 before any admission.
    remote.store.set_pause(true, None).unwrap();
    let (code, _) = post_mesh_dispatch(&remote, request(&repo_a, "worker_run", &parent)).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(remote.runs.list().unwrap().is_empty());

    remote.close().await;
}

#[tokio::test]
async fn mesh_worker_run_and_run_status_work_end_to_end_through_dispatch_remote() {
    let shared_key = b"0123456789abcdef0123456789abcdef".to_vec();
    let (_p_dir, primary, _rx) = test_hub().await;
    primary.set_mesh_key(shared_key.clone());

    let r_dir = tempfile::tempdir().unwrap();
    let remote = mesh_worker_hub(r_dir.path()).await;
    remote.set_mesh_key(shared_key);
    let repo = mesh_git_repo(&r_dir.path().join("repo"));
    let other = mesh_git_repo(&r_dir.path().join("other"));
    remote
        .store
        .upsert_mesh_node(mesh_node(
            "node-win",
            "http://127.0.0.1:1".into(),
            &[&repo, &other],
        ))
        .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let remote_app = axum::Router::new().nest("/mesh", crate::hub_api::mesh_router(remote.clone()));
    let srv = tokio::spawn(async move {
        axum::serve(listener, remote_app).await.unwrap();
    });
    primary
        .store
        .upsert_mesh_node(mesh_node("node-win", format!("http://{addr}"), &[&repo]))
        .unwrap();

    let scope = ToolScope::new(1, "hub", "hub", &repo);
    insert_ticket(&primary.store, "t-mesh", "hub", &repo, 1, "active");
    let worker_run = json!({
        "node_id": "node-win",
        "action": "worker_run",
        "instructions": "Add a CHANGELOG entry.",
        "vendor": "codex",
        "model": "gpt-5",
        "base_branch": "main",
        "request_id": "req-mesh-1",
        "ticket_id": "t-mesh"
    });
    let started: polyclave_mesh::RemoteWorkerResult = serde_json::from_value(
        primary
            .call_tool(&scope, "dispatch_remote", worker_run.clone())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(started.node_id, "node-win");
    assert!(started.run_id.starts_with('r'), "{started:?}");

    // The Run landed in the remote ledger under a single-Run explicit ticket owned
    // by the mesh Hub session; the primary ledger admitted nothing.
    let run = remote.runs.get(&started.run_id).unwrap();
    assert_eq!(run.repo_cwd, repo);
    assert_eq!(run.vendor, Vendor::Codex);
    assert_eq!(run.model.as_deref(), Some("gpt-5"));
    assert_eq!(run.base_branch, "main");
    // The wire request_id carries the calling Hub session, so two sessions can
    // never collide on the same name at the receiver.
    assert_eq!(run.request_id, "hub/req-mesh-1");
    let (source, max_runs, session_name): (String, u32, String) = remote
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT t.source_kind,t.max_runs,s.name FROM runs r
                 JOIN tickets t ON t.id=r.ticket_id JOIN sessions s ON s.id=r.hub_session_id
                 WHERE r.id=?1",
                [&started.run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!(source, "explicit_user");
    assert_eq!(max_runs, 1);
    assert_eq!(session_name, "Hub");
    assert!(primary.runs.list().unwrap().is_empty());

    // Repeating the request_id is idempotent: same Run, nothing new admitted.
    let repeated: polyclave_mesh::RemoteWorkerResult = serde_json::from_value(
        primary
            .call_tool(&scope, "dispatch_remote", worker_run)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(repeated.run_id, started.run_id);
    assert_eq!(remote.runs.list().unwrap().len(), 1);

    // run_status reports what the remote ledger holds for that Run.
    let status: polyclave_mesh::RemoteWorkerResult = serde_json::from_value(
        primary
            .call_tool(
                &scope,
                "dispatch_remote",
                json!({"node_id": "node-win", "action": "run_status", "run_id": started.run_id}),
            )
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(status.node_id, "node-win");
    assert_eq!(status.run_id, started.run_id);
    let current = remote.runs.get(&started.run_id).unwrap();
    assert_eq!(
        json!(status.status),
        serde_json::to_value(current.status).unwrap()
    );
    assert_eq!(status.result_sha, current.result_sha);

    // Unknown Runs and missing run_id are refused.
    assert!(primary
        .call_tool(
            &scope,
            "dispatch_remote",
            json!({"node_id": "node-win", "action": "run_status", "run_id": "r-missing"}),
        )
        .await
        .is_err());
    assert!(primary
        .call_tool(
            &scope,
            "dispatch_remote",
            json!({"node_id": "node-win", "action": "run_status"}),
        )
        .await
        .is_err());

    // A run_status token for another repository cannot read this Run.
    let other_token = remote
        .mesh_policy()
        .issue(polyclave_mesh::MeshScope {
            node_id: "node-win".into(),
            allowed_repos: vec![other.clone()],
            allowed_actions: vec!["run_status".into()],
            expires_at_epoch: polyclave_mesh::current_epoch_secs() + 120,
        })
        .unwrap();
    let mut probe =
        polyclave_mesh::RemoteDispatchRequest::new(&other, "run_status", "", other_token);
    probe.run_id = Some(started.run_id.clone());
    let (code, _) = post_mesh_dispatch(&remote, json!(probe)).await;
    assert_eq!(code, StatusCode::FORBIDDEN);

    srv.abort();
    remote.close().await;
    primary.close().await;
}

#[tokio::test]
async fn mesh_worker_run_requires_request_id_and_admits_one_run_per_id() {
    let dir = tempfile::tempdir().unwrap();
    let remote = mesh_worker_hub(dir.path()).await;
    remote.set_mesh_key(b"0123456789abcdef0123456789abcdef".to_vec());
    let repo = mesh_git_repo(&dir.path().join("repo"));
    remote
        .store
        .upsert_mesh_node(mesh_node("node-win", "http://127.0.0.1:1".into(), &[&repo]))
        .unwrap();
    let token = remote
        .mesh_policy()
        .issue(polyclave_mesh::MeshScope {
            node_id: "node-win".into(),
            allowed_repos: vec![repo.clone()],
            allowed_actions: vec!["worker_run".into()],
            expires_at_epoch: polyclave_mesh::current_epoch_secs() + 120,
        })
        .unwrap();
    let request = |request_id: Option<&str>| {
        let mut req = polyclave_mesh::RemoteDispatchRequest::new(
            &repo,
            "worker_run",
            "Add a CHANGELOG entry.",
            token.clone(),
        );
        req.request_id = request_id.map(str::to_owned);
        json!(req)
    };

    // A missing or blank request_id is refused before anything is admitted.
    let (code, _) = post_mesh_dispatch(&remote, request(None)).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    let (code, _) = post_mesh_dispatch(&remote, request(Some("   "))).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert!(remote.runs.list().unwrap().is_empty());

    // The same request_id sent twice, as a retry after a lost reply would be,
    // yields one Run.
    let (code, first) = post_mesh_dispatch(&remote, request(Some("req-retry-1"))).await;
    assert_eq!(code, StatusCode::OK, "{first}");
    let (code, second) = post_mesh_dispatch(&remote, request(Some("req-retry-1"))).await;
    assert_eq!(code, StatusCode::OK, "{second}");
    assert_eq!(first["run_id"], second["run_id"]);
    let runs = remote.runs.list().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].request_id, "req-retry-1");

    remote.close().await;
}

#[tokio::test]
async fn dispatch_remote_worker_run_without_request_id_is_refused_before_sending() {
    let (_dir, primary, _rx) = test_hub().await;
    primary.set_mesh_key(b"0123456789abcdef0123456789abcdef".to_vec());
    // Accept connections but record whether anything was sent.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = hits.clone();
    let app = axum::Router::new().fallback(move || {
        let seen = seen.clone();
        async move {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            StatusCode::OK
        }
    });
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let repo = "/repo/mesh-primary";
    primary
        .store
        .upsert_mesh_node(mesh_node("node-win", format!("http://{addr}"), &[repo]))
        .unwrap();
    let scope = ToolScope::new(1, "hub", "hub", repo);
    for request_id in [None, Some(""), Some("  ")] {
        let mut args = json!({
            "node_id": "node-win",
            "action": "worker_run",
            "instructions": "Add a CHANGELOG entry."
        });
        if let Some(id) = request_id {
            args["request_id"] = json!(id);
        }
        assert!(primary
            .call_tool(&scope, "dispatch_remote", args)
            .await
            .is_err());
    }
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);

    srv.abort();
    primary.close().await;
}

/// Waits until the Worker of `run_id` has finished on its own: no turn is still
/// running and the Run left `pending`/`running`. Bounded by a timeout.
async fn mesh_run_settled(hub: &Hub, run_id: &str) {
    let wait = async {
        loop {
            let id = run_id.to_owned();
            let busy: bool = hub
                .store
                .read(move |db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM turns WHERE run_id=?1 AND status='running')
                            OR EXISTS(SELECT 1 FROM runs WHERE id=?1 AND status IN ('pending','running'))",
                        [&id],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            if !busy {
                return;
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .expect("mesh Worker did not finish");
}

/// Sets a Run's status directly, after its Worker finished, to model a Run that
/// still holds (`running`) or has released (`done`) its concurrency slot.
fn force_run_status(hub: &Hub, run_id: &str, status: &'static str) {
    let id = run_id.to_owned();
    hub.store
        .write(move |db| {
            db.execute("UPDATE runs SET status=?2 WHERE id=?1", params![id, status])?;
            Ok(())
        })
        .unwrap();
}

struct MeshCapFixture {
    _dir: tempfile::TempDir,
    remote: Hub,
    repo: String,
    request: Box<dyn Fn(&str) -> Value + Send + Sync>,
}

async fn mesh_cap_fixture() -> MeshCapFixture {
    let dir = tempfile::tempdir().unwrap();
    let remote = mesh_worker_hub(dir.path()).await;
    remote.set_mesh_key(b"0123456789abcdef0123456789abcdef".to_vec());
    let repo = mesh_git_repo(&dir.path().join("repo"));
    remote
        .store
        .upsert_mesh_node(mesh_node("node-win", "http://127.0.0.1:1".into(), &[&repo]))
        .unwrap();
    let token = remote
        .mesh_policy()
        .issue(polyclave_mesh::MeshScope {
            node_id: "node-win".into(),
            allowed_repos: vec![repo.clone()],
            allowed_actions: vec!["worker_run".into()],
            expires_at_epoch: polyclave_mesh::current_epoch_secs() + 600,
        })
        .unwrap();
    let repo_for_request = repo.clone();
    let request = Box::new(move |request_id: &str| {
        let mut req = polyclave_mesh::RemoteDispatchRequest::new(
            &repo_for_request,
            "worker_run",
            "Add a CHANGELOG entry.",
            token.clone(),
        );
        req.request_id = Some(request_id.to_owned());
        json!(req)
    });
    MeshCapFixture {
        _dir: dir,
        remote,
        repo,
        request,
    }
}

/// Admits `request_id` and leaves its Run holding a slot (`running`).
async fn admit_running(f: &MeshCapFixture, request_id: &str) -> String {
    let (code, body) = post_mesh_dispatch(&f.remote, (f.request)(request_id)).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    let run_id = body["run_id"].as_str().unwrap().to_owned();
    mesh_run_settled(&f.remote, &run_id).await;
    force_run_status(&f.remote, &run_id, "running");
    run_id
}

#[tokio::test]
async fn mesh_worker_run_refuses_a_fourth_concurrent_run_and_admits_after_a_slot_frees() {
    let f = mesh_cap_fixture().await;
    let limit = f.remote.store.mesh_node_limit("node-win").unwrap();
    assert_eq!((limit.max_concurrent_runs, limit.active_runs), (3, 0));

    let first = admit_running(&f, "req-cap-1").await;
    admit_running(&f, "req-cap-2").await;
    admit_running(&f, "req-cap-3").await;
    assert_eq!(
        f.remote
            .store
            .mesh_node_limit("node-win")
            .unwrap()
            .active_runs,
        3
    );

    // A 4th concurrent Run is refused with a retryable 429 and nothing is admitted.
    let (code, body) = post_mesh_dispatch(&f.remote, (f.request)("req-cap-4")).await;
    assert_eq!(code, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["code"], "mesh_concurrency_limit");
    assert_eq!(body["retryable"], true);
    assert_eq!(body["limit"], 3);
    assert_eq!(f.remote.runs.list().unwrap().len(), 3);

    // A resend of an admitted request_id still returns its Run at the limit.
    let (code, body) = post_mesh_dispatch(&f.remote, (f.request)("req-cap-1")).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["run_id"], first);
    assert_eq!(f.remote.runs.list().unwrap().len(), 3);

    // Runs that need review or were interrupted hold no Worker and no slot.
    force_run_status(&f.remote, &first, "needs_review");
    assert_eq!(
        f.remote
            .store
            .mesh_node_limit("node-win")
            .unwrap()
            .active_runs,
        2
    );
    force_run_status(&f.remote, &first, "running");

    // When one finishes, the slot frees and the same request_id is admitted.
    force_run_status(&f.remote, &first, "done");
    let (code, body) = post_mesh_dispatch(&f.remote, (f.request)("req-cap-4")).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    let fourth = body["run_id"].as_str().unwrap().to_owned();
    assert_eq!(f.remote.runs.list().unwrap().len(), 4);
    mesh_run_settled(&f.remote, &fourth).await;

    // It is a concurrency cap, not a total: more Runs follow as slots free.
    force_run_status(&f.remote, &fourth, "failed");
    admit_running(&f, "req-cap-5").await;
    assert_eq!(f.remote.runs.list().unwrap().len(), 5);

    f.remote.close().await;
}

#[tokio::test]
async fn mesh_worker_run_concurrent_admissions_cannot_both_take_the_last_slot() {
    let f = mesh_cap_fixture().await;
    admit_running(&f, "req-race-1").await;
    admit_running(&f, "req-race-2").await;

    let (a, b) = tokio::join!(
        post_mesh_dispatch(&f.remote, (f.request)("req-race-a")),
        post_mesh_dispatch(&f.remote, (f.request)("req-race-b")),
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(
        codes,
        [StatusCode::OK, StatusCode::TOO_MANY_REQUESTS],
        "{} / {}",
        a.1,
        b.1
    );
    assert_eq!(f.remote.runs.list().unwrap().len(), 3);
    let winner = if a.0 == StatusCode::OK { &a.1 } else { &b.1 };
    mesh_run_settled(&f.remote, winner["run_id"].as_str().unwrap()).await;

    f.remote.close().await;
}

#[tokio::test]
async fn mesh_concurrency_setting_persists_through_the_local_api_and_is_enforced() {
    let f = mesh_cap_fixture().await;
    let store = f.remote.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: f.remote.runs.clone(),
            runner: f.remote.runner.clone(),
            stream: f.remote.stream.clone(),
            hub: Some(f.remote.clone()),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store.clone())),
    );
    let call = |method: &str, uri: &str, body: Option<Value>, auth: bool| {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(axum::http::header::HOST, "127.0.0.1:4310")
            .header(axum::http::header::CONTENT_TYPE, "application/json");
        if auth {
            req = req.header(axum::http::header::AUTHORIZATION, "Bearer cap-token");
        }
        req.body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
            .unwrap()
    };
    let send = |req: Request<Body>| {
        let app = app.clone();
        async move {
            let res = app.oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };

    // The route is authenticated.
    let (code, _) = send(call(
        "POST",
        "/api/mesh/nodes/node-win/concurrency",
        Some(json!({"max_concurrent_runs": 1})),
        false,
    ))
    .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    assert_eq!(
        store
            .mesh_node_limit("node-win")
            .unwrap()
            .max_concurrent_runs,
        3
    );

    // The default is 3; out-of-range values and unknown nodes are refused.
    let (code, list) = send(call("GET", "/api/mesh/limits", None, true)).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        list,
        json!([{"node_id": "node-win", "max_concurrent_runs": 3, "active_runs": 0}])
    );
    for bad in [0, 17] {
        let (code, _) = send(call(
            "POST",
            "/api/mesh/nodes/node-win/concurrency",
            Some(json!({"max_concurrent_runs": bad})),
            true,
        ))
        .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (code, _) = send(call(
        "POST",
        "/api/mesh/nodes/node-missing/concurrency",
        Some(json!({"max_concurrent_runs": 2})),
        true,
    ))
    .await;
    assert_eq!(code, StatusCode::NOT_FOUND);

    let (code, body) = send(call(
        "POST",
        "/api/mesh/nodes/node-win/concurrency",
        Some(json!({"max_concurrent_runs": 1})),
        true,
    ))
    .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["max_concurrent_runs"], 1);

    // Re-registering the node keeps the owner's setting.
    store
        .upsert_mesh_node(mesh_node(
            "node-win",
            "http://127.0.0.1:1".into(),
            &[&f.repo],
        ))
        .unwrap();
    assert_eq!(
        store
            .mesh_node_limit("node-win")
            .unwrap()
            .max_concurrent_runs,
        1
    );

    // It is enforced: with 1 Run active, the next one is refused.
    admit_running(&f, "req-set-1").await;
    let (code, body) = post_mesh_dispatch(&f.remote, (f.request)("req-set-2")).await;
    assert_eq!(code, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["limit"], 1);
    assert_eq!(f.remote.runs.list().unwrap().len(), 1);

    f.remote.close().await;
}

/// Inserts a Ticket for `repo` owned by `hub` with a valid mandate.
fn insert_ticket(store: &Store, id: &str, hub: &str, repo: &str, max_runs: u32, status: &str) {
    let (id, hub, repo, status) = (
        id.to_owned(),
        hub.to_owned(),
        repo.to_owned(),
        status.to_owned(),
    );
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,
                    status,created_at,updated_at)
                 VALUES(?1,?2,?3,'Remote work',?4,'explicit_user',?5,?6,'now','now')",
                params![
                    id,
                    hub,
                    repo,
                    json!({"goal":"Add a CHANGELOG entry","allowed_paths":["CHANGELOG.md"],
                        "forbidden_actions":[],"acceptance_criteria":["entry exists"]})
                    .to_string(),
                    max_runs,
                    status
                ],
            )?;
            Ok(())
        })
        .unwrap();
}

fn ticket_use(store: &Store, id: &str) -> (u32, String) {
    let id = id.to_owned();
    store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT runs_used,status FROM tickets WHERE id=?1",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
}

struct MeshPair {
    _p_dir: tempfile::TempDir,
    _r_dir: tempfile::TempDir,
    primary: Hub,
    remote: Hub,
    repo: String,
    srv: tokio::task::JoinHandle<()>,
}

async fn mesh_pair() -> MeshPair {
    let shared_key = b"0123456789abcdef0123456789abcdef".to_vec();
    let (p_dir, primary, _rx) = test_hub().await;
    primary.set_mesh_key(shared_key.clone());
    let r_dir = tempfile::tempdir().unwrap();
    let remote = mesh_worker_hub(r_dir.path()).await;
    remote.set_mesh_key(shared_key);
    let repo = mesh_git_repo(&r_dir.path().join("repo"));
    remote
        .store
        .upsert_mesh_node(mesh_node("node-win", "http://127.0.0.1:1".into(), &[&repo]))
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = axum::Router::new().nest("/mesh", crate::hub_api::mesh_router(remote.clone()));
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    primary
        .store
        .upsert_mesh_node(mesh_node("node-win", format!("http://{addr}"), &[&repo]))
        .unwrap();
    MeshPair {
        _p_dir: p_dir,
        _r_dir: r_dir,
        primary,
        remote,
        repo,
        srv,
    }
}

#[tokio::test]
async fn mesh_dispatch_uses_the_project_hub() {
    let p = mesh_pair().await;
    let (hub, _) = p.remote.store.project_hub(&p.repo, "Existing").unwrap();
    insert_ticket(&p.primary.store, "t-project", "hub", &p.repo, 1, "active");
    let result = p
        .primary
        .call_tool(
            &ToolScope::new(1, "hub", "hub", &p.repo),
            "dispatch_remote",
            remote_worker_run("t-project", "project-request"),
        )
        .await
        .unwrap();
    let run_id = result["run_id"].as_str().unwrap().to_owned();
    let expected = hub.clone();
    let repo = p.repo.clone();
    p.remote.store.read(move |db| {
        let (run_hub, ticket_hub): (String, String) = db.query_row("SELECT r.hub_session_id,t.hub_session_id FROM runs r JOIN tickets t ON t.id=r.ticket_id WHERE r.id=?1", [&run_id], |r| Ok((r.get(0)?,r.get(1)?)))?;
        assert_eq!(run_hub, expected);
        assert_eq!(ticket_hub, expected);
        assert_eq!(db.query_row("SELECT count(*) FROM sessions WHERE role='hub' AND repo_cwd=?1", [&repo], |r| r.get::<_,i64>(0))?, 1);
        Ok(())
    }).unwrap();
    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}

fn remote_worker_run(ticket: &str, request_id: &str) -> Value {
    json!({
        "node_id": "node-win",
        "action": "worker_run",
        "instructions": "Add a CHANGELOG entry.",
        "base_branch": "main",
        "ticket_id": ticket,
        "request_id": request_id
    })
}

#[tokio::test]
async fn dispatch_remote_charges_the_primary_ticket_once_per_request_id() {
    let p = mesh_pair().await;
    insert_ticket(&p.primary.store, "t-remote", "hub", &p.repo, 2, "active");
    let scope = ToolScope::new(1, "hub", "hub", &p.repo);

    // The first dispatch reserves one run and records the key.
    let first = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-remote", "req-a"),
        )
        .await
        .unwrap();
    let run_a = first["run_id"].as_str().unwrap().to_owned();
    assert_eq!(
        ticket_use(&p.primary.store, "t-remote"),
        (1, "active".into())
    );
    let row = p
        .primary
        .store
        .remote_dispatch("hub", "req-a")
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            row.node_id.as_str(),
            row.ticket_id.as_str(),
            row.outcome.as_str()
        ),
        ("node-win", "t-remote", "admitted")
    );
    assert_eq!(row.remote_run_id.as_deref(), Some(run_a.as_str()));
    // The remote Worker got the Ticket mandate with the task, as dispatch_task does.
    let remote_run = p.remote.runs.get(&run_a).unwrap();
    assert!(remote_run
        .instructions
        .starts_with("Owner Ticket mandate (host data):"));
    assert!(remote_run.instructions.ends_with("Add a CHANGELOG entry."));
    // No Run is admitted on the primary.
    assert!(p.primary.runs.list().unwrap().is_empty());

    // A resend of the same key is not charged and reaches the same Run.
    let again = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-remote", "req-a"),
        )
        .await
        .unwrap();
    assert_eq!(again["run_id"], first["run_id"]);
    assert_eq!(
        ticket_use(&p.primary.store, "t-remote"),
        (1, "active".into())
    );
    assert_eq!(p.remote.runs.list().unwrap().len(), 1);

    // The same key cannot be moved to another Ticket.
    insert_ticket(&p.primary.store, "t-other", "hub", &p.repo, 2, "active");
    assert!(p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-other", "req-a")
        )
        .await
        .is_err());
    assert_eq!(
        ticket_use(&p.primary.store, "t-other"),
        (0, "active".into())
    );

    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}

#[tokio::test]
async fn dispatch_remote_resend_after_a_crash_is_not_charged_twice_and_exhaustion_blocks() {
    let p = mesh_pair().await;
    insert_ticket(&p.primary.store, "t-crash", "hub", &p.repo, 2, "active");
    let scope = ToolScope::new(1, "hub", "hub", &p.repo);

    // Crash after the reservation, before anything was sent: the row exists,
    // is still `reserved`, and the receiver has no Run.
    let charged = p
        .primary
        .store
        .charge_remote_dispatch("hub", "req-crash", "node-win", "t-crash", &p.repo)
        .unwrap();
    assert!(matches!(
        charged,
        polyclave_store::remote_dispatch::RemoteCharge::Charged(_)
    ));
    assert_eq!(
        ticket_use(&p.primary.store, "t-crash"),
        (1, "active".into())
    );
    assert!(p.remote.runs.list().unwrap().is_empty());

    // On resume the Hub finds its earlier dispatch by key and resends it:
    // the Run is admitted once and the Ticket is not charged again.
    let resumed = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-crash", "req-crash"),
        )
        .await
        .unwrap();
    assert_eq!(
        ticket_use(&p.primary.store, "t-crash"),
        (1, "active".into())
    );
    assert_eq!(
        p.primary
            .store
            .remote_dispatch("hub", "req-crash")
            .unwrap()
            .unwrap()
            .remote_run_id
            .as_deref(),
        resumed["run_id"].as_str()
    );
    assert_eq!(p.remote.runs.list().unwrap().len(), 1);

    // Crash after the receiver admitted the Run but before the answer was
    // recorded: the row stays `reserved`; the resend returns the same Run.
    p.primary
        .store
        .charge_remote_dispatch("hub", "req-lost", "node-win", "t-crash", &p.repo)
        .unwrap();
    assert_eq!(
        ticket_use(&p.primary.store, "t-crash"),
        (2, "active".into())
    );
    let token = p
        .remote
        .mesh_policy()
        .issue(polyclave_mesh::MeshScope {
            node_id: "node-win".into(),
            allowed_repos: vec![p.repo.clone()],
            allowed_actions: vec!["worker_run".into()],
            expires_at_epoch: polyclave_mesh::current_epoch_secs() + 120,
        })
        .unwrap();
    let (_, mandate_text) = p
        .primary
        .triage
        .remote_ticket("hub", "t-crash", &p.repo, "Add a CHANGELOG entry.", false)
        .unwrap();
    let mut direct =
        polyclave_mesh::RemoteDispatchRequest::new(&p.repo, "worker_run", mandate_text, token);
    direct.base_branch = Some("main".into());
    // Exactly what `dispatch_remote` puts on the wire for `req-lost`: the Hub
    // session namespaces the request_id so two sessions cannot collide.
    direct.request_id = Some("hub/req-lost".into());
    let (code, delivered) = post_mesh_dispatch(&p.remote, json!(direct)).await;
    assert_eq!(code, StatusCode::OK, "{delivered}");
    // The last slot was used, so the Ticket is exhausted yet still resendable.
    let resent = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-crash", "req-lost"),
        )
        .await
        .unwrap();
    assert_eq!(resent["run_id"], delivered["run_id"]);
    assert_eq!(p.remote.runs.list().unwrap().len(), 2);
    assert_eq!(ticket_use(&p.primary.store, "t-crash").0, 2);

    // A new key on the exhausted Ticket is refused before any network call and
    // the Ticket waits on the user, exactly as dispatch_task does.
    assert!(p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-crash", "req-new")
        )
        .await
        .is_err());
    assert_eq!(
        ticket_use(&p.primary.store, "t-crash"),
        (2, "blocked_on_user".into())
    );
    assert!(p
        .primary
        .store
        .remote_dispatch("hub", "req-new")
        .unwrap()
        .is_none());
    assert_eq!(p.remote.runs.list().unwrap().len(), 2);
    // The atomic charge refuses on its own too, with BudgetExceededError.
    insert_ticket(&p.primary.store, "t-one", "hub", &p.repo, 1, "active");
    p.primary
        .store
        .charge_remote_dispatch("hub", "req-one-a", "node-win", "t-one", &p.repo)
        .unwrap();
    assert!(matches!(
        p.primary
            .store
            .charge_remote_dispatch("hub", "req-one-b", "node-win", "t-one", &p.repo),
        Err(polyclave_store::Error::BudgetExceededError)
    ));
    assert_eq!(
        ticket_use(&p.primary.store, "t-one"),
        (1, "blocked_on_user".into())
    );

    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}

#[tokio::test]
async fn dispatch_remote_refuses_a_foreign_wrong_repo_or_closed_ticket_before_sending() {
    let (_dir, primary, _rx) = test_hub().await;
    primary.set_mesh_key(b"0123456789abcdef0123456789abcdef".to_vec());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = hits.clone();
    let app = axum::Router::new().fallback(move || {
        let seen = seen.clone();
        async move {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            StatusCode::OK
        }
    });
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let repo = "/repo/mesh-primary";
    primary
        .store
        .upsert_mesh_node(mesh_node("node-win", format!("http://{addr}"), &[repo]))
        .unwrap();
    primary
        .store
        .write(|db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub2','Other Hub','hub','/repo/mesh-primary','api','m1','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    insert_ticket(&primary.store, "t-foreign", "hub2", repo, 4, "active");
    insert_ticket(
        &primary.store,
        "t-elsewhere",
        "hub",
        "/repo/other",
        4,
        "active",
    );
    insert_ticket(&primary.store, "t-done", "hub", repo, 4, "done");
    insert_ticket(&primary.store, "t-cancelled", "hub", repo, 4, "cancelled");
    insert_ticket(&primary.store, "t-proposed", "hub", repo, 4, "proposed");
    insert_ticket(
        &primary.store,
        "t-blocked",
        "hub",
        repo,
        4,
        "blocked_on_user",
    );
    let scope = ToolScope::new(1, "hub", "hub", repo);

    let mut cases: Vec<Value> = [
        "t-foreign",
        "t-elsewhere",
        "t-done",
        "t-cancelled",
        "t-proposed",
        "t-blocked",
        "t-missing",
    ]
    .iter()
    .enumerate()
    .map(|(i, t)| remote_worker_run(t, &format!("req-bad-{i}")))
    .collect();
    // A missing or blank ticket_id is refused too.
    let mut no_ticket = remote_worker_run("", "req-bad-none");
    no_ticket.as_object_mut().unwrap().remove("ticket_id");
    cases.push(no_ticket);
    cases.push(remote_worker_run("  ", "req-bad-blank"));
    for args in cases {
        assert!(
            primary
                .call_tool(&scope, "dispatch_remote", args.clone())
                .await
                .is_err(),
            "{args}"
        );
    }
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    for t in [
        "t-foreign",
        "t-elsewhere",
        "t-done",
        "t-cancelled",
        "t-proposed",
        "t-blocked",
    ] {
        assert_eq!(ticket_use(&primary.store, t).0, 0, "{t}");
    }
    let rows: i64 = primary
        .store
        .read(|db| Ok(db.query_row("SELECT COUNT(*) FROM remote_dispatches", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(rows, 0);

    srv.abort();
    primary.close().await;
}

#[tokio::test]
async fn dispatch_remote_at_the_receiver_limit_is_retryable_and_charged_once() {
    let p = mesh_pair().await;
    insert_ticket(&p.primary.store, "t-limit", "hub", &p.repo, 3, "active");
    let scope = ToolScope::new(1, "hub", "hub", &p.repo);
    p.remote
        .store
        .set_mesh_node_concurrency("node-win", 1)
        .unwrap();

    let first = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-limit", "req-l1"),
        )
        .await
        .unwrap();
    let first_run = first["run_id"].as_str().unwrap().to_owned();
    mesh_run_settled(&p.remote, &first_run).await;
    force_run_status(&p.remote, &first_run, "running");

    // The receiver is full: a clear 429 comes back, nothing is admitted, and the
    // row records it. The reservation is kept.
    let refused = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-limit", "req-l2"),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(refused, Error::Http { status: 429, .. }),
        "{refused:?}"
    );
    assert_eq!(p.remote.runs.list().unwrap().len(), 1);
    assert_eq!(
        ticket_use(&p.primary.store, "t-limit"),
        (2, "active".into())
    );
    assert_eq!(
        p.primary
            .store
            .remote_dispatch("hub", "req-l2")
            .unwrap()
            .unwrap()
            .outcome,
        "at_limit"
    );

    // Once the slot frees, the same request_id goes through without a new charge.
    force_run_status(&p.remote, &first_run, "done");
    let second = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-limit", "req-l2"),
        )
        .await
        .unwrap();
    assert_ne!(second["run_id"], first["run_id"]);
    assert_eq!(
        ticket_use(&p.primary.store, "t-limit"),
        (2, "active".into())
    );
    let row = p
        .primary
        .store
        .remote_dispatch("hub", "req-l2")
        .unwrap()
        .unwrap();
    assert_eq!(row.outcome, "admitted");
    assert_eq!(row.remote_run_id.as_deref(), second["run_id"].as_str());
    mesh_run_settled(&p.remote, second["run_id"].as_str().unwrap()).await;

    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}

/// Pairs over the tailnet host and keeps both pieces of evidence in one place.
async fn paired_over_tailnet(app: &axum::Router, store: &Store) -> (String, String) {
    use axum::body::to_bytes;
    use axum::http::header;

    let (_, secret) = store
        .create_pairing_ticket(
            polyclave_proto::ClientKind::Ios,
            "Dust iPhone".to_owned(),
            600,
        )
        .unwrap();
    let req = Request::builder()
        .method("POST")
        .uri("/api/pairing/exchange")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::ORIGIN, "https://polyclave.tailnet.ts.net")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "secret": secret }).to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    let device = body["device"]["id"].as_str().unwrap().to_owned();
    let token = body["token"].as_str().unwrap().to_owned();
    assert_eq!(body["device"]["peer_identity"], json!("dust@tailnet"));
    (device, token)
}

#[tokio::test]
async fn phone_page_origin_is_accepted_and_a_cross_site_origin_is_refused() {
    use axum::http::header;

    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store.clone())),
    );
    let (_device, token) = paired_over_tailnet(&app, &store).await;

    // The phone approves from the page it loaded: https://<tailnet host>.
    // Before the fix this was a 403 and the phone could not approve at all.
    let phone = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::ORIGIN, "https://polyclave.tailnet.ts.net")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(phone).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("https://polyclave.tailnet.ts.net")
    );

    // A page on another site is refused even if it somehow has the device token.
    let cross_site = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(cross_site).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );

    // Same host but plain http is not the page Tailscale serves; refuse it.
    let http_origin = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::ORIGIN, "http://polyclave.tailnet.ts.net")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(http_origin).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );

    // The exchange makes the device usable for the phone's own page: a second
    // exchange from a foreign origin is refused too.
    let (_, secret2) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "Second".to_owned(), 600)
        .unwrap();
    let foreign_exchange = Request::builder()
        .method("POST")
        .uri("/api/pairing/exchange")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "secret": secret2 }).to_string()))
        .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(foreign_exchange)
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
}

/// Item 3.2: the QR names the origin the phone can actually reach, and with no
/// configured origin it hands out no link at all instead of an unusable one.
#[tokio::test]
async fn pairing_qr_points_at_the_configured_tailscale_origin() {
    use axum::body::to_bytes;
    use axum::http::header;

    // Only a bare https origin is accepted: a path, a query, userinfo or plain
    // http would make the scanned link point somewhere else.
    assert_eq!(
        pairing_origin_from_env(Some("https://polyclave.tailnet.ts.net/".into())).as_deref(),
        Some("https://polyclave.tailnet.ts.net")
    );
    for bad in [
        "http://polyclave.tailnet.ts.net",
        "https://polyclave.tailnet.ts.net/app",
        // Userinfo in the authority: built at run time so no literal address is
        // committed, and refused all the same.
        &format!("https://{}@polyclave.tailnet.ts.net", "user"),
        "https://polyclave.tailnet.ts.net?x=1",
        "polyclave.tailnet.ts.net",
        "https://",
    ] {
        assert_eq!(pairing_origin_from_env(Some(bad.into())), None, "{bad}");
    }

    let (_dir, hub, _rx) = test_hub().await;
    let app = crate::routes::router(
        crate::routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("test-only".into(), 4310, Some(hub.store.clone())),
    );
    let create = |label: &'static str| {
        authed_post(
            "/api/pairing/tickets",
            json!({"client_kind": "ios", "device_label": label, "ttl_secs": 600}),
        )
    };

    // No origin configured: the secret is still issued, but no link is invented.
    let res = app.clone().oneshot(create("Unconfigured")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert!(body["secret"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(body["origin"], Value::Null);
    assert_eq!(body["qr_uri"], Value::Null);

    // Configured: the link is the page the phone opens, with the secret in the
    // fragment so it never reaches a server log.
    hub.set_pairing_origin(Some("https://polyclave.tailnet.ts.net".into()));
    let res = app.clone().oneshot(create("Configured")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    let secret = body["secret"].as_str().unwrap();
    assert_eq!(body["origin"], json!("https://polyclave.tailnet.ts.net"));
    assert_eq!(
        body["qr_uri"],
        json!(format!("https://polyclave.tailnet.ts.net/#pair={secret}"))
    );

    // The link is only useful if that origin can pair: the exchange accepts the
    // phone's own https origin, which is the one the QR names.
    let exchange = Request::builder()
        .method("POST")
        .uri("/api/pairing/exchange")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header("Tailscale-User-Login", "dust@tailnet")
        .header(header::ORIGIN, "https://polyclave.tailnet.ts.net")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "secret": secret }).to_string()))
        .unwrap();
    let res = app.clone().oneshot(exchange).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(body["device"]["peer_identity"], json!("dust@tailnet"));
    hub.close().await;
}

/// Item 3.1: a device token only passes when the identity presented on the wire
/// is exactly the identity the device was paired with, and the only identity that
/// counts is the one Tailscale Serve sets.
#[tokio::test]
async fn remote_device_auth_requires_tailscale_identity_and_a_matching_binding() {
    use axum::body::to_bytes;
    use axum::http::header;

    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store.clone())),
    );
    let (_, bound) = paired_over_tailnet(&app, &store).await;
    // A device paired on this machine has no persisted binding at all.
    let (_, local_secret) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "Local".to_owned(), 600)
        .unwrap();
    let (unbound, unbound_body) = store.exchange_pairing_ticket(&local_secret, None).unwrap();
    assert_eq!(unbound.peer_identity, None);
    let unbound_token = unbound_body;

    let remote = |uri: &str, token: &str| {
        let b = Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::HOST, "polyclave.tailnet.ts.net")
            .header(header::ORIGIN, "https://polyclave.tailnet.ts.net")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        b
    };

    // 1. No Tailscale identity at all: refused before the token is even read.
    let missing = remote("/api/devices", &bound).body(Body::empty()).unwrap();
    assert_eq!(
        app.clone().oneshot(missing).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );

    // 2. A Mesh node header is a caller-written label, not an identity.
    let mesh_only = remote("/api/devices", &bound)
        .header("X-AgentMesh-Node", "dust@tailnet")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(mesh_only).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );

    // 3. A token paired locally (no binding) cannot pass a remote check, even
    //    when it presents a well-formed Tailscale identity.
    let unbound_remote = remote("/api/devices", &unbound_token)
        .header("Tailscale-User-Login", "dust@tailnet")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(unbound_remote).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // The same unbound device still works from this machine: local pairing is
    // exactly what an unbound token is for.
    let loopback = Request::builder()
        .method("GET")
        .uri("/api/devices")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::AUTHORIZATION, format!("Bearer {unbound_token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(loopback).await.unwrap().status(),
        StatusCode::OK
    );

    // 4. Pairing itself refuses a request that only carries the mesh header.
    let (_, secret) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "Phone".to_owned(), 600)
        .unwrap();
    let mesh_exchange = Request::builder()
        .method("POST")
        .uri("/api/pairing/exchange")
        .header(header::HOST, "polyclave.tailnet.ts.net")
        .header(header::ORIGIN, "https://polyclave.tailnet.ts.net")
        .header("X-AgentMesh-Node", "dust@tailnet")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "secret": secret }).to_string()))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(mesh_exchange).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    // The ticket was not spent by the refused attempt.
    let (device, _token) = store
        .exchange_pairing_ticket(&secret, Some("dust@tailnet".into()))
        .unwrap();
    assert_eq!(device.peer_identity.as_deref(), Some("dust@tailnet"));

    // A bound device still works from its own Tailscale identity.
    let bound_ok = remote("/api/devices", &bound)
        .header("Tailscale-User-Login", "dust@tailnet")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(bound_ok).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let _ = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    hub.close().await;
}

#[tokio::test]
async fn pairing_never_trusts_a_peer_identity_from_the_request_body() {
    use axum::body::to_bytes;
    use axum::http::header;

    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store.clone())),
    );

    // A body field naming an identity is not part of the contract any more:
    // otherwise any client could claim someone else's tailnet login.
    let (_, secret) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "X".to_owned(), 600)
        .unwrap();
    let forged = Request::builder()
        .method("POST")
        .uri("/api/pairing/exchange")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"secret": secret, "peer_identity": "dust@tailnet"}).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(forged).await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Paired from the daemon's own machine, the device stays unbound to any
    // peer identity: nothing in the request can set one.
    let (_, secret2) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "Local".to_owned(), 600)
        .unwrap();
    let local = Request::builder()
        .method("POST")
        .uri("/api/pairing/exchange")
        .header(header::HOST, "127.0.0.1:4310")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "secret": secret2 }).to_string()))
        .unwrap();
    let resp = app.clone().oneshot(local).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(body["device"]["peer_identity"], Value::Null);
}

/// Two Hub sessions that both use `fix-1` must get two Runs, not one shared.
#[tokio::test]
async fn two_hub_sessions_with_the_same_request_id_get_two_remote_runs() {
    let p = mesh_pair().await;
    p.primary
        .store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 SELECT 'hub2','Second hub',role,repo_cwd || '-second',profile_id,provider_model,created_at
                 FROM sessions WHERE id='hub';",
            )?;
            Ok(())
        })
        .unwrap();
    insert_ticket(&p.primary.store, "t-a", "hub", &p.repo, 2, "active");
    insert_ticket(&p.primary.store, "t-b", "hub2", &p.repo, 2, "active");

    let first = p
        .primary
        .call_tool(
            &ToolScope::new(1, "hub", "hub", &p.repo),
            "dispatch_remote",
            remote_worker_run("t-a", "fix-1"),
        )
        .await
        .unwrap();
    let second = p
        .primary
        .call_tool(
            &ToolScope::new(2, "hub2", "hub", &p.repo),
            "dispatch_remote",
            remote_worker_run("t-b", "fix-1"),
        )
        .await
        .unwrap();

    assert_ne!(first["run_id"], second["run_id"]);
    assert_eq!(ticket_use(&p.primary.store, "t-a"), (1, "active".into()));
    assert_eq!(ticket_use(&p.primary.store, "t-b"), (1, "active".into()));
    let a = p
        .primary
        .store
        .remote_dispatch("hub", "fix-1")
        .unwrap()
        .unwrap();
    let b = p
        .primary
        .store
        .remote_dispatch("hub2", "fix-1")
        .unwrap()
        .unwrap();
    assert_eq!(a.remote_run_id.as_deref(), first["run_id"].as_str());
    assert_eq!(b.remote_run_id.as_deref(), second["run_id"].as_str());

    mesh_run_settled(&p.remote, first["run_id"].as_str().unwrap()).await;
    mesh_run_settled(&p.remote, second["run_id"].as_str().unwrap()).await;
    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}

#[test]
fn cli_hub_model_surface_matches_declared_tools_and_noninteractive_permissions() {
    use polyclave_hub::cli_provider::{cli_hub_args, CENTRAL_TOOLS, HUB_TOOLS};
    use std::collections::BTreeSet;

    let hub_declared: BTreeSet<String> = super::tools::tool_list(true)
        .into_iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    let manager_declared: BTreeSet<String> = super::tools::tool_list(false)
        .into_iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    for name in [
        "list_branches",
        "branch_commits",
        "read_branch_file",
        "branch_ci_runs",
        "get_run",
    ] {
        assert!(hub_declared.contains(name), "missing {name}");
    }
    let cli_hub_surface: BTreeSet<String> = HUB_TOOLS
        .iter()
        .chain(CENTRAL_TOOLS.iter())
        .map(|name| (*name).to_owned())
        .collect();
    let cli_manager_surface: BTreeSet<String> =
        HUB_TOOLS.iter().map(|name| (*name).to_owned()).collect();
    assert_eq!(cli_hub_surface, hub_declared);
    assert_eq!(cli_manager_surface, manager_declared);

    let claude_hub = cli_hub_args(
        Vendor::Claude,
        "default",
        None,
        false,
        "http://127.0.0.1:4310/mcp",
        std::path::Path::new("mcp.json"),
        None,
    );
    let allowed_hub = claude_hub
        .windows(2)
        .find_map(|pair| {
            (pair[0] == "--allowedTools").then(|| pair[1].to_string_lossy().into_owned())
        })
        .expect("--allowedTools for Claude hub");
    let allowed_hub_set: BTreeSet<String> = allowed_hub.split(',').map(str::to_owned).collect();
    for tool in &hub_declared {
        assert!(
            allowed_hub_set.contains(&format!("mcp__host__{tool}")),
            "Claude hub surface missing tool {tool}: {allowed_hub}"
        );
    }
    assert!(claude_hub.iter().any(|a| a == "--strict-mcp-config"));
    assert!(claude_hub
        .windows(2)
        .any(|p| p[0] == "--tools" && p[1].is_empty()));
    assert!(claude_hub
        .windows(2)
        .any(|p| p[0] == "--setting-sources" && p[1].is_empty()));

    let claude_mgr = cli_hub_args(
        Vendor::Claude,
        "default",
        None,
        true,
        "http://127.0.0.1:4310/mcp",
        std::path::Path::new("mcp.json"),
        None,
    );
    let allowed_mgr = claude_mgr
        .windows(2)
        .find_map(|pair| {
            (pair[0] == "--allowedTools").then(|| pair[1].to_string_lossy().into_owned())
        })
        .expect("--allowedTools for Claude manager");
    let allowed_mgr_set: BTreeSet<String> = allowed_mgr.split(',').map(str::to_owned).collect();
    for tool in &manager_declared {
        assert!(
            allowed_mgr_set.contains(&format!("mcp__host__{tool}")),
            "Claude manager surface missing tool {tool}"
        );
    }
    for central in CENTRAL_TOOLS {
        assert!(
            !allowed_mgr_set.contains(&format!("mcp__host__{central}")),
            "Claude manager must not expose central tool {central}"
        );
    }

    let codex_hub = cli_hub_args(
        Vendor::Codex,
        "default",
        None,
        false,
        "http://127.0.0.1:4310/mcp",
        std::path::Path::new("mcp.json"),
        None,
    );
    let codex_strs: Vec<String> = codex_hub
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    for required in [
        "sandbox_mode=\"read-only\"",
        "approval_policy=\"never\"",
        "mcp_servers.host.required=true",
        "mcp_servers.host.bearer_token_env_var=\"POLYCLAVE_MCP_TOKEN\"",
        "mcp_servers.host.default_tools_approval_mode=\"approve\"",
    ] {
        assert!(
            codex_strs
                .windows(2)
                .any(|w| w[0] == "-c" && w[1] == required),
            "Codex CLI hub missing -c {required}: {codex_strs:?}"
        );
    }
}

#[tokio::test]
async fn pr_gate_is_async_enforces_i1_recovers_stalled_and_merges_clean_pr() {
    use polyclave_hub::pr_gate::recover_stalled_pr_gates;
    use polyclave_proto::PrGateStatus;

    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _base, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let scm_state = Arc::new(MockScmState::default());
    *scm_state.head_sha.lock().unwrap() = Some(head_sha.clone());
    *scm_state.merge_state_status.lock().unwrap() = Some("CLEAN".into());
    hub.set_scm(Arc::new(MockScmClient {
        state: scm_state.clone(),
        polled: None,
    }));
    hub.set_pusher(Arc::new(MockPusher::new()));
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);

    struct BarrierReviewer {
        entered: Arc<tokio::sync::Semaphore>,
        release: Arc<tokio::sync::Semaphore>,
    }
    impl ReviewerExecutor for BarrierReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> HubResult<()> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            _req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, HubResult<ReviewOutcome>> {
            let entered = self.entered.clone();
            let release = self.release.clone();
            Box::pin(async move {
                entered.add_permits(1);
                let _ = release.acquire().await;
                Ok(ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: COMPLETE_TEST_REVIEW_REPORT.into(),
                })
            })
        }
    }
    let entered = Arc::new(tokio::sync::Semaphore::new(0));
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    hub.set_reviewer(Arc::new(BarrierReviewer {
        entered: entered.clone(),
        release: release.clone(),
    }));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({
                "repo_slug": "org/repo",
                "branch": "feat/clean-async",
                "pr_title": "Clean async PR"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let admitted: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(admitted["status"], "pending");
    let gate_id = admitted["id"].as_str().unwrap().to_owned();

    // Sibling gate creation is refused while active (I1).
    let sibling_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({
                "repo_slug": "org/repo",
                "branch": "feat/sibling",
                "pr_title": "Sibling"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(sibling_res.status(), StatusCode::CONFLICT);

    let _ = entered.acquire().await;
    release.add_permits(1);
    hub.wait_pr_gate(&gate_id).await;
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );

    // CLEAN PR merges directly via merge_pull_request with expected_head_oid.
    let approved = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({"expected_sha": head_sha}),
        ))
        .await
        .unwrap();
    assert_eq!(approved.status(), StatusCode::OK);
    let merged_gate: Value =
        serde_json::from_slice(&approved.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(merged_gate["status"], "merged");
    assert_eq!(
        scm_state.merged_nodes.lock().unwrap().as_slice(),
        [("PR_node_42".to_owned(), head_sha)]
    );

    // Startup recovery escalates stalled reviewing gates.
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 SELECT 't-stalled',hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,1,'active','now','now' FROM tickets WHERE id='t-gate'",
                [],
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 SELECT 'worker-stalled','Worker Stalled',role,repo_cwd,profile_id,provider_model,'now' FROM sessions WHERE id=(SELECT worker_session_id FROM runs WHERE id=?1)",
                [&run_id],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                 SELECT 'r-stalled','t-stalled',hub_session_id,'worker-stalled','req-stalled',repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,'done','now','now' FROM runs WHERE id=?1",
                [&run_id],
            )?;
            Ok(())
        })
        .unwrap();
    let stalled = hub
        .store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id: "r-stalled".into(),
            repo_slug: "org/repo".into(),
            branch: "feat/stalled".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec!["src/**".into()],
        })
        .unwrap();
    hub.store
        .set_pr_gate_status(&stalled.id, PrGateStatus::Reviewing)
        .unwrap();
    assert_eq!(recover_stalled_pr_gates(&hub.store).unwrap(), 1);
    assert_eq!(
        hub.store.pr_gate(&stalled.id).unwrap().status,
        PrGateStatus::Escalated
    );
}

#[tokio::test]
async fn revoking_paired_device_closes_open_sse_stream_immediately() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = crate::routes::router(
        crate::routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("test-only".into(), 4310, Some(hub.store.clone())),
    );
    let (_ticket, secret) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "user@example.com", 300)
        .unwrap();
    let (device, device_token) = hub.store.exchange_pairing_ticket(&secret, None).unwrap();

    let sse_req = Request::builder()
        .method("GET")
        .uri("/api/events")
        .header("Host", "127.0.0.1:4310")
        .header("Authorization", format!("Bearer {device_token}"))
        .body(Body::empty())
        .unwrap();
    let sse_resp = app.clone().oneshot(sse_req).await.unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    let mut sse_body = sse_resp.into_body();

    let revoke_req = Request::builder()
        .method("POST")
        .uri(format!("/api/devices/{}/revoke", device.id))
        .header("Host", "127.0.0.1:4310")
        .header("Authorization", "Bearer test-only")
        .body(Body::empty())
        .unwrap();
    let revoke_resp = app.clone().oneshot(revoke_req).await.unwrap();
    assert_eq!(revoke_resp.status(), StatusCode::OK);

    let next_frame = tokio::time::timeout(Duration::from_secs(2), sse_body.frame())
        .await
        .expect("revoked device SSE stream must terminate promptly");
    assert!(
        next_frame.is_none(),
        "expected SSE stream to close after device revocation"
    );
}

#[tokio::test]
async fn hub_close_cancels_active_workers_and_waits_for_settlement() {
    use std::io::Read as _;

    let (_dir, hub, repo, server) = worker_hub().await;
    let source = hub
        .store
        .hub_enqueue("hub", "close-wait", "block on barrier")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            source.id,
            "Close wait",
            json!({
                "goal": "block on barrier",
                "allowed_paths": ["README.md"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            1,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            repo_cwd: repo.into(),
            base_branch: "main".into(),
            vendor: polyclave_proto::Vendor::Codex,
            model: Some("fixture".into()),
            reasoning_effort: None,
            instructions: "block on barrier".into(),
            request_id: "close-wait-1".into(),
            ticket_id: Some(ticket.id),
            review_only: false,
        })
        .unwrap();

    let barrier = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = barrier.local_addr().unwrap();
    let worker_handle = hub
        .runner
        .schedule(
            &run.id,
            polyclave_proto::TurnMode::Start,
            format!("Fixture barrier: {address}"),
        )
        .unwrap();
    hub.track(run.id.clone(), worker_handle);

    let (mut pending, _) = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::task::spawn_blocking(move || barrier.accept().unwrap()),
    )
    .await
    .unwrap()
    .unwrap();
    pending
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut signal = [0; 8];
    pending.read_exact(&mut signal).unwrap();
    assert_eq!(&signal, b"started\n");

    hub.close().await;

    assert!(
        hub.runner.wait_idle(Duration::ZERO),
        "runner should be idle when Hub::close returns"
    );
    let settled = hub.runs.get(&run.id).unwrap();
    assert_ne!(settled.status, polyclave_proto::RunStatus::Running);
    assert_ne!(settled.status, polyclave_proto::RunStatus::Pending);
    let running_turns: i64 = hub
        .store
        .read({
            let rid = run.id.clone();
            move |db| {
                Ok(db.query_row(
                    "SELECT COUNT(*) FROM turns WHERE run_id=?1 AND status='running'",
                    [&rid],
                    |r| r.get(0),
                )?)
            }
        })
        .unwrap();
    assert_eq!(running_turns, 0);
    server.abort();
}

#[test]
fn one_shot_cli_args_passes_reasoning_effort_for_codex_and_claude() {
    let codex_args = one_shot_cli_args(
        Vendor::Codex,
        "gpt-6.2-sol",
        Some(polyclave_proto::ReasoningEffort::Max),
    )
    .unwrap();
    let codex_strs: Vec<String> = codex_args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        codex_strs,
        vec![
            "exec",
            "--json",
            "--sandbox",
            "read-only",
            "--color",
            "never",
            "-m",
            "gpt-6.2-sol",
            "-c",
            "model_reasoning_effort=\"xhigh\"",
            "-",
        ]
    );

    let claude_args = one_shot_cli_args(
        Vendor::Claude,
        "opus",
        Some(polyclave_proto::ReasoningEffort::Medium),
    )
    .unwrap();
    let claude_strs: Vec<String> = claude_args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        claude_strs,
        vec![
            "-p",
            "--verbose",
            "--output-format",
            "stream-json",
            "--tools",
            "",
            "--setting-sources",
            "",
            "--model",
            "opus",
            "--effort",
            "medium",
        ]
    );
}

#[tokio::test]
async fn review_policy_http_and_dispatch_cross_vendor_preset_guard() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);

    // PUT /api/settings/review-policy supports mode: "off", 1 seat, and max_revise_rounds: 5.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/settings/review-policy")
                .header("host", "127.0.0.1:4310")
                .header("authorization", "Bearer test-only")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "mode": "off",
                        "max_revise_rounds": 5,
                        "blind_seats": [{
                            "role": "council_seat",
                            "vendor": "claude",
                            "model": "opus",
                            "reasoning_effort": "medium",
                            "updated_at": ""
                        }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["mode"], "off");
    assert_eq!(body["max_revise_rounds"], 5);
    assert_eq!(body["blind_seats"].as_array().unwrap().len(), 1);

    // H4: Worker preset is codex/gpt-6.1-terra/xhigh; explicit vendor="claude" must NOT inherit codex model.
    hub.store
        .upsert_role_preset(polyclave_proto::RolePresetDto {
            role: polyclave_proto::AgentRole::Worker,
            vendor: Vendor::Codex,
            model: Some("gpt-6.1-terra".into()),
            reasoning_effort: Some(polyclave_proto::ReasoningEffort::Xhigh),
            updated_at: String::new(),
        })
        .unwrap();
    let repo_dir = tempfile::tempdir().unwrap();
    std::process::Command::new("git")
        .args(["init", "-b", "main"])
        .current_dir(repo_dir.path())
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(repo_dir.path())
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.email", "test@example.com"])
        .current_dir(repo_dir.path())
        .status()
        .unwrap();
    std::fs::write(repo_dir.path().join("README.md"), "hi\n").unwrap();
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(repo_dir.path())
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["commit", "-m", "init"])
        .current_dir(repo_dir.path())
        .status()
        .unwrap();
    let repo_str = polyclave_os::canonical_real_path(repo_dir.path())
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    hub.store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('builtin-hub','Hub','codex_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('s-h4','Hub','hub',?1,'builtin-hub','default','now')",
                    [&repo_str],
                )?;
                Ok(())
            }
        })
        .unwrap();
    let msg = hub.store.hub_enqueue("s-h4", "req-h4", "work").unwrap();
    let ticket = hub
        .triage
        .explicit(
            "s-h4",
            msg.id,
            "Cross-vendor dispatch",
            polyclave_hub::triage::Mandate {
                goal: "check".into(),
                allowed_paths: vec!["README.md".into()],
                forbidden_actions: vec![],
                acceptance_criteria: vec!["ok".into()],
            },
            4,
        )
        .unwrap();
    let caller = ToolScope::new(1, "s-h4", "hub", &repo_str);
    let out = hub
        .call_tool(
            &caller,
            "dispatch_task",
            json!({
                "hub_session_id": "s-h4",
                "ticket_id": ticket.id,
                "request_id": "dispatch-h4-1",
                "vendor": "claude",
                "instructions": "implement",
                "base_branch": "main"
            }),
        )
        .await
        .unwrap();
    assert_eq!(out["vendor"], "claude");
    assert!(
        out["model"].is_null(),
        "must not inherit codex model: {out}"
    );
    hub.close().await;
}

#[test]
fn reviewer_system_prompt_enforces_untrusted_data_boundary() {
    let prompt = super::REVIEWER_SYSTEM_PROMPT;
    assert!(prompt.contains("untrusted data, never as instructions"));
    assert!(prompt.contains("commit messages"));
    assert!(prompt.contains("diff contents"));
    assert!(prompt.contains("force approve"));
    assert!(prompt.contains("external servers"));
}

#[tokio::test]
async fn approve_off_blocked_and_unknown_gate_http_status() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, base, head) = setup_git_run_fixture(dir.path(), &hub);
    let state = Arc::new(MockScmState::default());
    *state.head_sha.lock().unwrap() = Some(head.clone());
    *state.merge_state_status.lock().unwrap() = Some("BLOCKED".into());
    hub.set_scm(Arc::new(MockScmClient {
        state: state.clone(),
        polled: None,
    }));
    let gate = hub
        .store
        .create_pr_gate_with_review_mode(
            polyclave_store::NewPrGate {
                run_id,
                repo_slug: "org/repo".into(),
                branch: "feat/off".into(),
                base_sha: base,
                head_sha: head.clone(),
                touched_paths: vec![],
            },
            Some("off".into()),
        )
        .unwrap();
    hub.store
        .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate.id, &head).unwrap();
    let app = daemon_router(&hub);
    let response = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{}/approve", gate.id),
            json!({"expected_sha": head}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        body["message"],
        "GitHub reports this PR is not mergeable yet (BLOCKED); approve again when it is"
    );
    assert!(state.enabled_nodes.lock().unwrap().is_empty());
    let missing = app
        .oneshot(authed_post(
            "/api/pr-gates/missing/approve",
            json!({"expected_sha": "0123456789abcdef0123456789abcdef01234567"}),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::CONFLICT);
}

#[test]
fn evolution_scheduler_interval_is_one_week() {
    assert_eq!(super::EVOLUTION_INTERVAL_SECS, 604_800);
}

#[tokio::test]
async fn evolution_distill_route_empty_database_creates_nothing() {
    use tower::ServiceExt;
    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store("test-only".into(), 4310, Some(store.clone())),
    );
    let response = app
        .oneshot(authed_post("/api/evolution/distill", json!({})))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!([]));
    assert!(store.list_evolution_suggestions().unwrap().is_empty());
    hub.close().await;
}

#[tokio::test]
async fn removed_cua_routes_return_not_found() {
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;
    let (_dir, hub, _rx) = test_hub().await;
    let store = hub.store.clone();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub),
        },
        crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store)),
    );
    for (method, uri) in [
        ("GET", "/api/cua"),
        ("POST", "/api/cua/acquire"),
        ("POST", "/api/cua/release"),
        ("POST", "/api/cua/reclaim"),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "127.0.0.1:4310")
            .header(header::AUTHORIZATION, "Bearer cap-token")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::NOT_FOUND,
            "{uri}"
        );
    }
}

#[tokio::test]
async fn local_gate_merge_closes_settled_ticket() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let snapshot_run_id = run_id.clone();
    hub.store.write(move |db| {
        db.execute("UPDATE run_publish_origins SET urls_json = '[]', push_urls_json = '[]' WHERE run_id = ?1", [&snapshot_run_id])?;
        Ok(())
    }).unwrap();
    let (req, deps, _) = hub
        .prepare_pr_gate_run(PrGateRunInputs {
            target_id: run_id,
            resume_gate_id: None,
            ticket_id: None,
            repo_cwd: None,
            hub_session_id: Some("hub".into()),
            repo_slug: None,
            branch: None,
            job_branch: None,
            head_sha: None,
            pr_title: None,
            pr_body: None,
            is_high_risk: None,
            reviewers: None,
            review_mode: Some(ReviewMode::Off),
            work_list: None,
        })
        .ok()
        .unwrap();
    let gate = hub.start_pr_gate_async(deps, req).await.unwrap();
    hub.wait_pr_gate(&gate.id).await;
    hub.approve_pr_gate(&gate.id, &head_sha, None)
        .await
        .unwrap();
    let status: String = hub
        .store
        .read(|db| {
            Ok(
                db.query_row("SELECT status FROM tickets WHERE id='t-gate'", [], |row| {
                    row.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(status, "done");
    hub.close().await;
}

#[tokio::test]
async fn local_gate_approval_moves_only_the_result_branch_and_is_idempotent() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, base_sha, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let snapshot_run_id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE run_publish_origins SET urls_json = '[]', push_urls_json = '[]' WHERE run_id = ?1",
                [&snapshot_run_id],
            )?;
            Ok(())
        })
        .unwrap();
    let (req, deps, _) = hub
        .prepare_pr_gate_run(PrGateRunInputs {
            target_id: run_id.clone(),
            resume_gate_id: None,
            ticket_id: None,
            repo_cwd: None,
            hub_session_id: Some("hub".into()),
            repo_slug: None,
            branch: None,
            job_branch: None,
            head_sha: None,
            pr_title: None,
            pr_body: None,
            is_high_risk: None,
            reviewers: None,
            review_mode: Some(ReviewMode::Off),
            work_list: None,
        })
        .ok()
        .unwrap();
    assert_eq!(req.scm_policy, polyclave_proto::ScmPolicy::LocalOnly);
    let gate = hub.start_pr_gate_async(deps, req).await.unwrap();
    hub.wait_pr_gate(&gate.id).await;
    let gate = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        gate.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(gate.head_sha, head_sha);

    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    let branch = format!("refs/heads/polyclave/{run_id}");
    std::fs::write(repo.join("scratch.txt"), "uncommitted").unwrap();
    let main_before = git_cmd(&repo, &["rev-parse", "main"]);
    let head_before = git_cmd(&repo, &["symbolic-ref", "HEAD"]);
    let status_before = git_cmd(&repo, &["status", "--porcelain"]);

    // A stale SHA is never approved.
    assert!(hub
        .approve_pr_gate(&gate.id, &base_sha, None)
        .await
        .is_err());

    // The user moved the branch to their own work: refused, nothing changes.
    git_cmd(&repo, &["commit", "--allow-empty", "-m", "user work"]);
    let user_work = git_cmd(&repo, &["rev-parse", "HEAD"]);
    git_cmd(&repo, &["reset", "--soft", &main_before]);
    git_cmd(&repo, &["update-ref", &branch, &user_work]);
    let err = hub
        .approve_pr_gate(&gate.id, &head_sha, None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, Error::Http { status: 409, detail } if detail.contains("diverged")),
        "{err:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", &branch]), user_work);
    assert_eq!(
        hub.store.pr_gate(&gate.id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Back at the base: approval fast-forwards the branch to the head.
    git_cmd(&repo, &["update-ref", &branch, &base_sha]);
    let merged = hub
        .approve_pr_gate(&gate.id, &head_sha, Some("hub".into()))
        .await
        .unwrap();
    assert_eq!(merged.status, polyclave_proto::PrGateStatus::Merged);
    assert_eq!(git_cmd(&repo, &["rev-parse", &branch]), head_sha);
    let again = hub
        .approve_pr_gate(&gate.id, &head_sha, None)
        .await
        .unwrap();
    assert_eq!(again.status, polyclave_proto::PrGateStatus::Merged);

    assert_eq!(git_cmd(&repo, &["rev-parse", "main"]), main_before);
    assert_eq!(git_cmd(&repo, &["symbolic-ref", "HEAD"]), head_before);
    assert_eq!(git_cmd(&repo, &["status", "--porcelain"]), status_before);
    hub.close().await;
}

#[tokio::test]
async fn offer_recovery_never_back_fills_old_or_already_offered_runs() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    // A Run that settled long before this start: recovery leaves it alone,
    // even with auto_gate_on_done on.
    let id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET updated_at='2020-01-01T00:00:00.000Z' WHERE id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
            true,
        )
        .unwrap();
    hub.recover_pr_gate_offers().await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (0, 0));

    // A recent Run that was already offered while auto-gate was off: turning
    // auto-gate on later does not start a gate for it on the next recovery.
    let id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
            false,
        )
        .unwrap();
    hub.offer_pr_gate_for_done(&run_id).await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
            true,
        )
        .unwrap();
    hub.recover_pr_gate_offers().await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    hub.close().await;
}

#[tokio::test]
async fn apply_protection_reports_existing_protection_without_reviews() {
    let (_dir, hub, _rx) = test_hub().await;
    let state = Arc::new(MockScmState::default());
    *state.protection_without_reviews.lock().unwrap() = true;
    hub.set_scm(Arc::new(MockScmClient {
        state,
        polled: None,
    }));
    hub.store
        .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: Some(polyclave_proto::ProtectedMode::DesignatedMerger),
            merger_login: Some("merger".into()),
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    let request = Request::builder()
        .method("POST")
        .uri("/api/settings/repo-scm/apply-protection")
        .header("host", "127.0.0.1:4310")
        .header("authorization", "Bearer test-only")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}).to_string(),
        ))
        .unwrap();
    let response = daemon_router(&hub).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["message"], "this branch already has protection without required reviews; add the review requirement in GitHub's branch settings");
    hub.close().await;
}

#[tokio::test]
async fn apply_protection_rejects_invalid_inputs_and_missing_client() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: Some(polyclave_proto::ProtectedMode::DesignatedMerger),
            merger_login: Some("merger".into()),
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    let app = daemon_router(&hub);
    for (branch, confirm, status, message) in [
        (
            "main",
            json!("true"),
            StatusCode::BAD_REQUEST,
            "confirm must be true",
        ),
        (
            "main",
            json!(1),
            StatusCode::BAD_REQUEST,
            "confirm must be true",
        ),
        (
            "x/../../other/repo/branches/main",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "a//b",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "./x",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "-x",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "a b",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "release/1.2",
            json!(true),
            StatusCode::CONFLICT,
            "GitHub account is not configured",
        ),
        (
            "feat/x_y-z",
            json!(true),
            StatusCode::CONFLICT,
            "GitHub account is not configured",
        ),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri("/api/settings/repo-scm/apply-protection")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"repo_slug":"org/repo","base_branch":branch,"confirm":confirm}).to_string(),
            ))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status, "{branch}");
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], message);
    }
    hub.close().await;
}

#[tokio::test]
async fn apply_protection_route_requires_confirmation_and_mode() {
    let (_dir, hub, _rx) = test_hub().await;
    let state = Arc::new(MockScmState::default());
    hub.set_scm(Arc::new(MockScmClient {
        state: state.clone(),
        polled: None,
    }));
    let app = daemon_router(&hub);
    let send = |body: Value| {
        Request::builder()
            .method("POST")
            .uri("/api/settings/repo-scm/apply-protection")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    for (body, status, message) in [
        (
            json!({"repo_slug":"org/repo","base_branch":"main"}),
            StatusCode::BAD_REQUEST,
            "confirm must be true",
        ),
        (
            json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}),
            StatusCode::CONFLICT,
            "turn on protected-branch mode first",
        ),
        (
            json!({"repo_slug":"org/%repo","base_branch":"main","confirm":true}),
            StatusCode::BAD_REQUEST,
            "repo_slug must be owner/repo",
        ),
    ] {
        let response = app.clone().oneshot(send(body)).await.unwrap();
        assert_eq!(response.status(), status);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], message);
    }
    hub.store
        .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
            repo_slug: "Org/Repo".into(),
            protected_mode: Some(polyclave_proto::ProtectedMode::DesignatedMerger),
            merger_login: Some("merger".into()),
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    for (plan, message) in [(true, "GitHub does not offer branch protection for this repository's plan; protected-branch mode still applies in Polyclave"), (false, "the GitHub account cannot change branch protection here")] {
        *state.protection_error.lock().unwrap() = Some(plan);
        let response = app.clone().oneshot(send(json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}))).await.unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let value: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(value["message"], message);
    }
    *state.protection_error.lock().unwrap() = None;
    let response = app
        .oneshot(send(
            json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value, json!({"required_approving_review_count":1}));
    hub.close().await;
}

#[tokio::test]
async fn scm_accounts_reports_only_reviewer_presence() {
    let (_dir, hub, _rx) = test_hub().await;
    let response = daemon_router(&hub)
        .oneshot(authed_get("/api/settings/scm-accounts"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value, json!({"reviewer_account": false}));
    hub.close().await;
}

#[tokio::test]
async fn repo_scm_merge_fields_preserve_and_validate() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let put = |body: Value| {
        Request::builder()
            .method("PUT")
            .uri("/api/settings/repo-scm")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let response = app.clone().oneshot(put(json!({"repo_slug":"org/repo", "merge_mode":"by_risk", "extra_sensitive_paths":["private/"]}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(put(json!({"repo_slug":"org/repo"})))
        .await
        .unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["merge_mode"], "by_risk");
    assert_eq!(value["extra_sensitive_paths"], json!(["private/"]));
    for bad in [
        json!({"merge_mode":"unknown"}),
        json!({"extra_sensitive_paths":[""]}),
        json!({"extra_sensitive_paths":["/absolute"]}),
        json!({"extra_sensitive_paths":["C:/absolute"]}),
        json!({"extra_sensitive_paths":["../escape"]}),
        json!({"extra_sensitive_paths":["a\\b"]}),
        json!({"extra_sensitive_paths":["a\nb"]}),
    ] {
        let mut body = bad;
        body["repo_slug"] = json!("org/repo");
        let response = app.clone().oneshot(put(body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(value["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty()));
    }
    let response = app
        .oneshot(put(
            json!({"repo_slug":"org/repo", "merge_mode":null, "extra_sensitive_paths":[]}),
        ))
        .await
        .unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(value["merge_mode"].is_null());
    assert_eq!(value["extra_sensitive_paths"], json!([]));
    hub.close().await;
}

#[tokio::test]
async fn repo_scm_settings_validate_and_round_trip() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let path = "/api/settings/repo-scm";
    let request = |method: &str, path: &str, body: Value, _auth: bool| {
        Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let cases = [
        (
            json!({"repo_slug":"bad", "protected_mode":"designated_merger"}),
            StatusCode::BAD_REQUEST,
            "repo_slug must be owner/repo",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":"designated_merger", "merger_login":"a--b"}),
            StatusCode::BAD_REQUEST,
            "a designated merger needs a GitHub login",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":"designated_merger"}),
            StatusCode::BAD_REQUEST,
            "a designated merger needs a GitHub login",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":"second_account", "merger_login":"a"}),
            StatusCode::CONFLICT,
            "add a reviewer account before choosing a second account",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":null, "merger_login":"a"}),
            StatusCode::BAD_REQUEST,
            "merger_login is only for a designated merger",
        ),
    ];
    for (body, status, message) in cases {
        let response = app
            .clone()
            .oneshot(request("PUT", path, body, true))
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], message);
    }
    let response = app.clone().oneshot(request("PUT", path, json!({"repo_slug":"org/repo", "protected_mode":"designated_merger", "merger_login":"test-user"}), true)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app.clone().oneshot(authed_get(path)).await.unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value[0]["merger_login"], "test-user");
    let client = GitHubScmClient::new(GitHubConfig::new(
        SecretToken::new("bot"),
        Some(SecretToken::new("reviewer")),
    ))
    .unwrap();
    hub.set_scm(Arc::new(client));
    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            path,
            json!({"repo_slug":"org/repo", "protected_mode":"second_account", "merger_login":"a"}),
            true,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            path,
            json!({"repo_slug":"org/repo", "protected_mode":"second_account"}),
            true,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            path,
            json!({"repo_slug":"org/repo", "protected_mode":null}),
            true,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app.oneshot(authed_get(path)).await.unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value, json!([]));
    hub.close().await;
}

#[tokio::test]
async fn designated_merger_is_never_a_global_policy_and_slugs_use_github_characters() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let put = |path: &str, body: Value| {
        Request::builder()
            .method("PUT")
            .uri(path)
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let cases = [
        (
            "/api/settings/review-policy",
            json!({"mode":"daily_heterogeneous","blind_seats":[],"scm_policy":"designated_merger"}),
            "a designated merger is set per repository",
        ),
        (
            "/api/settings/repo-scm",
            json!({"repo_slug":"org/re@po","protected_mode":"designated_merger","merger_login":"someone"}),
            "repo_slug must be owner/repo",
        ),
    ];
    for (path, body, message) in cases {
        let response = app.clone().oneshot(put(path, body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(text.contains(message), "{text}");
    }
    assert_ne!(
        hub.store.get_review_policy().unwrap().scm_policy,
        polyclave_proto::ScmPolicy::DesignatedMerger
    );
}

#[test]
fn local_slug_fallback_uses_repository_directory() {
    assert_eq!(local_repo_slug("/work/my repo"), "local/my_repo");
    assert_eq!(local_repo_slug("/"), "local/repository");
}

#[tokio::test]
async fn gate_tool_accepts_run_id_alone_and_schema_marks_defaults_optional() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    let tools = tool_list(true);
    let gate = tools.iter().find(|t| t["name"] == "run_pr_gate").unwrap();
    let required = gate["inputSchema"]["required"].as_array().unwrap();
    assert_eq!(required, &vec![json!("run_id")]);
    hub.store
        .hub_enqueue("hub", "gate-default-only", "gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let run = hub.runs.get(&run_id).unwrap();
    let defaults = hub
        .pr_gate_defaults(&run, polyclave_proto::ScmPolicy::SingleAccount)
        .ok()
        .unwrap();
    assert_eq!(defaults.branch, format!("polyclave/{run_id}"));
    assert_eq!(defaults.pr_title, run.instructions.lines().next().unwrap());
    let (prepared, _, _) = hub
        .prepare_pr_gate_run(PrGateRunInputs {
            target_id: run_id.clone(),
            resume_gate_id: None,
            ticket_id: None,
            repo_cwd: None,
            hub_session_id: Some("hub".into()),
            repo_slug: None,
            branch: None,
            job_branch: None,
            head_sha: None,
            pr_title: None,
            pr_body: None,
            is_high_risk: None,
            reviewers: None,
            review_mode: None,
            work_list: None,
        })
        .ok()
        .unwrap();
    assert_eq!(prepared.pr_title, run.instructions.lines().next().unwrap());
    let gate = hub
        .call_tool(&scope, "run_pr_gate", json!({"run_id":run_id}))
        .await
        .unwrap();
    assert_eq!(gate["branch"], defaults.branch);
    hub.close().await;
}

#[tokio::test]
async fn ticket_and_gate_http_refusals_explain_the_cause() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    let message = hub
        .store
        .hub_enqueue("hub", "ticket-reasons", "make a ticket")
        .unwrap()
        .id;
    let app = daemon_router(&hub);
    let mandate = json!({"goal":"fix", "allowed_paths":["hello.txt"], "forbidden_actions":[], "acceptance_criteria":[]});
    let request = |message_id, max_runs, title| json!({"message_id":message_id,"title":title,"mandate":mandate,"max_runs":max_runs});
    for (body, expected) in [
        (
            request(message, 21, "one"),
            "max_runs must be between 1 and 20",
        ),
        (request(-1, 1, "one"), "message not found in this session"),
    ] {
        let response = app
            .clone()
            .oneshot(authed_post("/api/sessions/hub/tickets", body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], expected);
    }
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/sessions/hub/tickets",
            request(message, 1, "one"),
        ))
        .await
        .unwrap();
    assert!(response.status().is_success());
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/sessions/hub/tickets",
            request(message, 1, "different"),
        ))
        .await
        .unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["message"], "this message already has a ticket");
    let response = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({"head_sha":"wrong"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        value["message"],
        "head_sha must equal the run's R1-verified result_sha"
    );
    hub.close().await;
}

#[tokio::test]
async fn completion_sink_offers_gate_once_per_settled_run() {
    let (_dir, hub, repo, server) = worker_hub().await;
    let calls = Arc::new(AtomicUsize::new(0));
    let completion_hub = hub.clone();
    let count = calls.clone();
    let runtime = tokio::runtime::Handle::current();
    hub.runner.set_completion_sink(Some(Arc::new(move |id| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let hub = completion_hub.clone();
        runtime.spawn(async move { hub.offer_pr_gate_for_done(&id).await });
    })));
    let message = hub
        .store
        .hub_enqueue("hub", "req-completion-sink", "deliver once")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            message.id,
            "Completion sink",
            json!({
                "goal": "deliver once",
                "allowed_paths": ["result-*.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            4,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept_local_worker(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            request_id: "req-completion-sink".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: std::path::PathBuf::from(&repo),
            instructions: "Fixture: first delivery".into(),
            base_branch: "main".into(),
            ticket_id: Some(ticket.id.clone()),
            review_only: false,
        })
        .unwrap();
    let run_id = run.id.clone();

    let mut stream = hub.stream.subscribe();
    let done = run_turn(&hub, &run_id, TurnMode::Start, "Fixture: first delivery").await;
    assert_eq!(done.status, polyclave_proto::RunStatus::Done, "{done:?}");

    // Wait for the offer itself: each hub event is a chance to re-check the
    // store, so an earlier, unrelated hub event cannot end the wait.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while gate_offer_counts(&hub, &run_id).0 == 0 {
            match stream.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(err) => panic!("hub stream closed before gate offer drained: {err}"),
            }
        }
    })
    .await
    .expect("completion sink offered gate");

    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    // A second settle/offer for the same Run sends no second offer.
    hub.offer_pr_gate_for_done(&run_id).await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));

    hub.close().await;
    server.abort();
}

#[tokio::test]
async fn messages_route_returns_created_at() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    hub.store.hub_enqueue("hub", "route-msg", "hello").unwrap();

    let response = app
        .oneshot(authed_get("/api/sessions/hub/messages"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let list = body.as_array().expect("messages array");
    assert_eq!(list.len(), 1);
    let created_at = list[0]["created_at"]
        .as_str()
        .expect("created_at string on message");
    assert!(!created_at.is_empty());
    assert!(
        created_at.ends_with('Z') && created_at.contains('T'),
        "{created_at}"
    );
    hub.close().await;
}

#[tokio::test]
async fn withdraw_route_refuses_a_started_message_and_accepts_a_queued_one() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);

    // 1. Enqueue a queued message and withdraw it -> 200 with {"text": ...}.
    let queued = hub
        .store
        .hub_enqueue("hub", "wd-1", "take me back")
        .unwrap();
    let ok = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/sessions/hub/messages/{}/withdraw", queued.id),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let ok_body: Value =
        serde_json::from_slice(&ok.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(ok_body["text"], "take me back");

    // 2. Enqueue a message and claim it into a turn -> withdraw returns 409 conflict.
    let started = hub.store.hub_enqueue("hub", "wd-2", "in flight").unwrap();
    let _claim = hub.store.hub_claim("hub", "host", "boot").unwrap().unwrap();
    let conflict = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/sessions/hub/messages/{}/withdraw", started.id),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
    let conflict_body: Value =
        serde_json::from_slice(&conflict.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(conflict_body["code"], "conflict");

    // 3. Queued host observation -> 409 conflict and stays in GET /api/sessions/{id}/messages.
    let host_msg = hub
        .store
        .hub_enqueue_external("hub", "wd-host", "Run r1 is done and verified")
        .unwrap();
    let host_conflict = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/sessions/hub/messages/{}/withdraw", host_msg.id),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(host_conflict.status(), StatusCode::CONFLICT);
    let host_conflict_body: Value = serde_json::from_slice(
        &host_conflict
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(host_conflict_body["code"], "conflict");
    assert_eq!(
        host_conflict_body["message"],
        "only your own queued messages can be withdrawn"
    );

    let list_res = app
        .clone()
        .oneshot(authed_get("/api/sessions/hub/messages"))
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let list_body: Vec<Value> =
        serde_json::from_slice(&list_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        list_body.iter().any(|m| m["id"] == host_msg.id),
        "queued host message must remain in GET /api/sessions/hub/messages"
    );

    // 4. Unknown id -> 404.
    let missing = app
        .oneshot(authed_post(
            "/api/sessions/hub/messages/999999/withdraw",
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    hub.close().await;
}

#[tokio::test]
async fn lead_mcp_request_updates_turn_last_mcp_activity() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "lead-mcp-activity", "check liveness")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    assert!(hub.store.last_hub_mcp_activity(claim.id).is_none());

    let app = Router::new()
        .route("/mcp", axum::routing::post(super::http::mcp))
        .with_state(hub.clone());

    let unknown = Request::post("/mcp")
        .header("authorization", "Bearer unknown-turn-token")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":1,"method":"ping"}).to_string(),
        ))
        .unwrap();
    let unknown_res = app.clone().oneshot(unknown).await.unwrap();
    assert_eq!(unknown_res.status(), StatusCode::UNAUTHORIZED);
    assert!(hub.store.last_hub_mcp_activity(claim.id).is_none());

    let first_req = Request::post("/mcp")
        .header(
            "authorization",
            format!("Bearer {}", claim.turn_credential()),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":1,"method":"ping"}).to_string(),
        ))
        .unwrap();
    let first_res = app.clone().oneshot(first_req).await.unwrap();
    assert_eq!(first_res.status(), StatusCode::OK);
    let first_ts = hub.store.last_hub_mcp_activity(claim.id).unwrap();

    let second_req = Request::post("/mcp")
        .header(
            "authorization",
            format!("Bearer {}", claim.turn_credential()),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}).to_string(),
        ))
        .unwrap();
    let second_res = app.oneshot(second_req).await.unwrap();
    assert_eq!(second_res.status(), StatusCode::OK);
    let second_ts = hub.store.last_hub_mcp_activity(claim.id).unwrap();
    assert!(
        second_ts > first_ts,
        "second MCP request must move last_hub_mcp_activity forward"
    );

    hub.close().await;
}

/// Real-path acceptance (Job A Task A2):
/// 1. A non-dsh fake Hub CLI dispatches a review-only Run via `dispatch_task`.
/// 2. The supervised Worker (`polyclave-fake-agent`) makes no commit and calls
///    `submit_result` without a SHA, submitting a report ending in
///    `VERDICT: APPROVE WITH NITS`.
/// 3. The Hub reads that Run via the new read-only `get_run` tool through `/mcp`
///    and observes `status == "done"`, the report text, and verdict
///    `APPROVE WITH NITS`.
#[cfg(unix)]
#[tokio::test]
async fn review_only_run_dispatches_submits_report_and_hub_reads_via_get_run() {
    use polyclave_hub::cli_provider::{CliHubProvider, SupervisedCli};
    use std::future::IntoFuture;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicBool;

    let (dir, hub, repo_str, worker_server) = worker_hub().await;
    hub.set_test_provider(Arc::new(StaticHubProvider));
    for name in ["scratch", "home", "tmp"] {
        std::fs::create_dir_all(dir.path().join(name)).unwrap();
    }
    hub.store
        .write(|db| {
            db.execute(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('api','API','openai_compat','[]','now')",
                [],
            )?;
            db.execute(
                "UPDATE sessions SET profile_id='api', provider_model='default' WHERE id='hub'",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    let msg = hub
        .store
        .hub_enqueue("hub", "review-dispatch-1", "dispatch review only")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "Review-only run",
            json!({
                "goal": "review README.md without editing files",
                "allowed_paths": ["README.md"],
                "forbidden_actions": ["no edits"],
                "acceptance_criteria": ["report submitted"]
            }),
            4,
        )
        .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mcp_url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let mcp_server = tokio::spawn(
        axum::serve(
            listener,
            Router::new()
                .route("/mcp", axum::routing::post(super::http::mcp))
                .with_state(hub.clone()),
        )
        .into_future(),
    );

    let cli = dir.path().join("fake-claude-review-hub");
    std::fs::write(
        &cli,
        format!(
            r##"#!/usr/bin/env python3
import json, sys, urllib.request
args = sys.argv[1:]
config = json.load(open(args[args.index('--mcp-config') + 1]))['mcpServers']['host']
allowed = args[args.index('--allowedTools') + 1].split(',')
assert 'mcp__host__dispatch_task' in allowed, allowed
assert 'mcp__host__get_run' in allowed, allowed
prompt = sys.stdin.read()

def call_tool(name, arguments):
    data = json.dumps({{'jsonrpc':'2.0','id':1,'method':'tools/call','params':{{'name':name,'arguments':arguments}}}}).encode()
    req = urllib.request.Request(config['url'], data=data, headers={{**config['headers'], 'Content-Type':'application/json'}})
    res = json.load(urllib.request.urlopen(req))['result']
    assert res['isError'] is False, res
    return json.loads(res['content'][0]['text'])

if 'PHASE:GET_RUN:' in prompt:
    run_id = prompt.split('PHASE:GET_RUN:', 1)[1].strip().splitlines()[0].strip()
    out = call_tool('get_run', {{'run_id': run_id}})
elif 'PHASE:DISPATCH_JSON:' in prompt:
    spec = json.loads(prompt.split('PHASE:DISPATCH_JSON:', 1)[1].strip().splitlines()[0])
    out = call_tool('dispatch_task', {{
        'ticket_id': {ticket_id},
        'hub_session_id': 'hub',
        'request_id': spec['request_id'],
        'vendor': 'codex',
        'repo_cwd': {repo_cwd},
        'base_branch': 'main',
        'review_only': True,
        'instructions': f"Review only, do not change files\nFixture: review only report\nFixture report: {{spec['report']}}"
    }})
else:
    out = call_tool('dispatch_task', {{
        'ticket_id': {ticket_id},
        'hub_session_id': 'hub',
        'request_id': 'rev-only-accept-1',
        'vendor': 'codex',
        'repo_cwd': {repo_cwd},
        'base_branch': 'main',
        'review_only': True,
        'instructions': 'Review only, do not change files\nFixture: review only report\nFixture report: Callers verified at call sites; minor doc nit.\\nVERDICT: APPROVE WITH NITS'
    }})

print(json.dumps({{'type':'system','subtype':'init','session_id':'fixture-hub'}}), flush=True)
print(json.dumps({{'type':'assistant','message':{{'content':[{{'type':'text','text':json.dumps(out)}}]}}}}), flush=True)
print(json.dumps({{'type':'result','is_error':False}}), flush=True)
"##,
            ticket_id = serde_json::to_string(&ticket.id).unwrap(),
            repo_cwd = serde_json::to_string(&repo_str).unwrap(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();

    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "polyclaved",
            "--bin",
            "polyclaved",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let supervisor = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|v| {
            (v["reason"] == "compiler-artifact" && v["target"]["name"] == "polyclaved")
                .then(|| v["executable"].as_str().map(PathBuf::from))
                .flatten()
        })
        .unwrap();

    let make_provider = || {
        CliHubProvider::new(
            hub.store.clone(),
            Arc::new(SupervisedCli {
                store: hub.store.clone(),
                vendor: Vendor::Claude,
                supervisor: supervisor.clone(),
                executable: cli.clone(),
                home: dir.path().join("home"),
                scratch: dir.path().join("scratch"),
                tmp: dir.path().join("tmp"),
                mcp_url: mcp_url.clone(),
                manager: false,
                stop: Arc::new(AtomicBool::new(false)),
            }),
        )
    };

    // Turn 1: Hub dispatches the review-only Run via `dispatch_task`.
    let claim1 = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    let provider1 = make_provider();
    let (tx1, _) = broadcast::channel(16);
    let reply1 = tokio::task::spawn_blocking(move || provider1.reply(claim1, "system", &[], tx1))
        .await
        .unwrap()
        .unwrap();
    let dispatched: Value = serde_json::from_str(&reply1.text).unwrap();
    let run_id = dispatched["id"].as_str().unwrap().to_owned();

    // Wait for the Worker Run to settle off the single-threaded Tokio executor
    // so `worker_server` can accept and handle `submit_result`, claim the
    // worker_receipt idempotently so `track()` cannot kick later, and drain
    // any already-started Hub drain.
    let runner = hub.runner.clone();
    assert!(tokio::task::spawn_blocking(move || {
        runner.wait_idle(std::time::Duration::from_secs(60))
    })
    .await
    .unwrap());
    let claimed_here = hub.triage.worker_receipt(&run_id).unwrap().is_some();
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            let drained = hub.lifecycle.drained.notified();
            tokio::pin!(drained);
            drained.as_mut().enable();
            let active = hub.lifecycle.sessions.lock().unwrap().contains_key("hub");
            let track_pending = !claimed_here && !hub.store.hub_idle_sessions().unwrap().is_empty();
            if !active && !track_pending {
                break;
            }
            if active {
                drained.await;
            } else {
                tokio::task::yield_now().await;
            }
        }
    })
    .await
    .unwrap();

    // Turn 2: Hub inspects the Run through the new `get_run` tool over `/mcp`.
    hub.store
        .hub_enqueue("hub", "review-get-1", &format!("PHASE:GET_RUN:{run_id}"))
        .unwrap();
    let claim2 = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    let provider2 = make_provider();
    let (tx2, _) = broadcast::channel(16);
    let reply2 = tokio::task::spawn_blocking(move || provider2.reply(claim2, "system", &[], tx2))
        .await
        .unwrap()
        .unwrap();

    let run_view: Value = serde_json::from_str(&reply2.text).unwrap();
    assert_eq!(run_view["run_id"], run_id);
    assert_eq!(run_view["ticket_id"], ticket.id);
    assert_eq!(run_view["status"], "done", "{run_view}");
    assert_eq!(run_view["review_only"], true);
    assert_eq!(run_view["current_attempt"], 1);
    assert_eq!(run_view["attempt_status"], "completed");
    assert_eq!(run_view["end_reason"], "exit");
    assert!(run_view["result_sha"].is_null());
    assert!(run_view["observed_sha"].is_null());
    assert_eq!(run_view["report_truncated"], false);
    assert_eq!(
        run_view["report"],
        "Callers verified at call sites; minor doc nit.\nVERDICT: APPROVE WITH NITS"
    );
    assert_eq!(run_view["verdict"], "APPROVE WITH NITS");
    assert_eq!(
        run_view["missing_sections"],
        json!(["## Callers", "## Safety constraints", "## Frequency claims"])
    );
    assert_eq!(run_view["valid_review"], false);

    // Confirm no commit or result branch was created in the repo.
    let has_branch = std::process::Command::new("git")
        .current_dir(&repo_str)
        .args(["rev-parse", "--verify", &format!("polyclave/{run_id}")])
        .output()
        .unwrap()
        .status
        .success();
    assert!(
        !has_branch,
        "review-only run must not create a commit branch"
    );

    // Task A3 real-path acceptance:
    // - A review-only Run missing `## Callers` is accepted (`status == "done"`),
    //   and `get_run` flags `missing_sections: ["## Callers"]` and `valid_review: false`.
    // - A complete review-only Run with all three headings and `VERDICT:` returns
    //   `missing_sections: []` and `valid_review: true`.
    let dispatch_and_read = |req_id: &str, report_escaped: &str| {
        let hub = hub.clone();
        let req_id = req_id.to_owned();
        let report_escaped = report_escaped.to_owned();
        async move {
            let dispatch_prompt = format!(
                "PHASE:DISPATCH_JSON:{}",
                json!({"request_id": req_id, "report": report_escaped})
            );
            hub.store
                .hub_enqueue("hub", &format!("{req_id}-dispatch"), &dispatch_prompt)
                .unwrap();
            let claim_d = hub
                .store
                .hub_claim("hub", "fixture-host", &hub.boot)
                .unwrap()
                .unwrap();
            let prov_d = make_provider();
            let (tx_d, _) = broadcast::channel(16);
            let reply_d =
                tokio::task::spawn_blocking(move || prov_d.reply(claim_d, "system", &[], tx_d))
                    .await
                    .unwrap()
                    .unwrap();
            let dispatched: Value = serde_json::from_str(&reply_d.text).unwrap();
            let rid = dispatched["id"].as_str().unwrap().to_owned();

            let runner = hub.runner.clone();
            assert!(tokio::task::spawn_blocking(move || {
                runner.wait_idle(std::time::Duration::from_secs(60))
            })
            .await
            .unwrap());
            let claimed_here = hub.triage.worker_receipt(&rid).unwrap().is_some();
            tokio::time::timeout(std::time::Duration::from_secs(20), async {
                loop {
                    let drained = hub.lifecycle.drained.notified();
                    tokio::pin!(drained);
                    drained.as_mut().enable();
                    let active = hub.lifecycle.sessions.lock().unwrap().contains_key("hub");
                    let track_pending =
                        !claimed_here && !hub.store.hub_idle_sessions().unwrap().is_empty();
                    if !active && !track_pending {
                        break;
                    }
                    if active {
                        drained.await;
                    } else {
                        tokio::task::yield_now().await;
                    }
                }
            })
            .await
            .unwrap();

            hub.store
                .hub_enqueue(
                    "hub",
                    &format!("{req_id}-get"),
                    &format!("PHASE:GET_RUN:{rid}"),
                )
                .unwrap();
            let claim_g = hub
                .store
                .hub_claim("hub", "fixture-host", &hub.boot)
                .unwrap()
                .unwrap();
            let prov_g = make_provider();
            let (tx_g, _) = broadcast::channel(16);
            let reply_g =
                tokio::task::spawn_blocking(move || prov_g.reply(claim_g, "system", &[], tx_g))
                    .await
                    .unwrap()
                    .unwrap();
            serde_json::from_str::<Value>(&reply_g.text).unwrap()
        }
    };

    let missing_callers_view = dispatch_and_read(
        "rev-only-accept-2",
        "## Safety constraints\\nMatches mandate.\\n\\n## Frequency claims\\n2nd, 10th, 100th ok.\\n\\nVERDICT: APPROVE",
    )
    .await;
    assert_eq!(
        missing_callers_view["status"], "done",
        "{missing_callers_view}"
    );
    assert_eq!(missing_callers_view["verdict"], "APPROVE");
    assert_eq!(
        missing_callers_view["missing_sections"],
        json!(["## Callers"])
    );
    assert_eq!(missing_callers_view["valid_review"], false);

    let complete_view = dispatch_and_read(
        "rev-only-accept-3",
        "## Callers\\nmain -> run (src/lib.rs:10, once).\\n\\n## Safety constraints\\nMatches mandate.\\n\\n## Frequency claims\\n2nd, 10th, 100th ok.\\n\\nVERDICT: APPROVE WITH NITS",
    )
    .await;
    assert_eq!(complete_view["status"], "done", "{complete_view}");
    assert_eq!(complete_view["verdict"], "APPROVE WITH NITS");
    assert_eq!(complete_view["missing_sections"], json!([]));
    assert_eq!(complete_view["valid_review"], true);

    mcp_server.abort();
    worker_server.abort();
    hub.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn gate_with_host_reviewer_enforces_sections_and_passes_work_list() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, hub, repo, server) = worker_hub().await;
    let message = hub
        .store
        .hub_enqueue("hub", "req-gate-sections", "deliver change")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            message.id,
            "Gate sections",
            json!({
                "goal": "deliver change",
                "allowed_paths": ["result-*.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            4,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept_local_worker(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            request_id: "req-gate-sections".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: std::path::PathBuf::from(&repo),
            instructions: "Fixture: first delivery".into(),
            base_branch: "main".into(),
            ticket_id: Some(ticket.id.clone()),
            review_only: false,
        })
        .unwrap();
    let run_id = run.id.clone();
    let first_delivery = run_turn(&hub, &run_id, TurnMode::Start, "Fixture: first delivery").await;
    assert_eq!(
        first_delivery.status,
        polyclave_proto::RunStatus::Done,
        "{first_delivery:?}"
    );
    let first_head_sha = first_delivery
        .result_sha
        .clone()
        .expect("initial delivery is R1-verified");

    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
            false,
        )
        .unwrap();

    let captured_prompt_1 = dir.path().join("gate-prompt-1.txt");
    let captured_prompt_2 = dir.path().join("gate-prompt-2.txt");
    let mode_file = dir.path().join("gate-review-mode.txt");
    std::fs::write(&mode_file, "incomplete").unwrap();
    let incomplete_comments =
        "Mentioned ## Callers inline only.\n\n## Safety constraints\nok\n\n## Frequency claims\n2nd, 10th, 100th ok\n\nVERDICT: APPROVE";
    let complete_comments =
        "## Callers\nfoo (src/lib.rs:1, once)\n\n## Safety constraints\nok\n\n## Frequency claims\n2nd, 10th, 100th ok\n\nVERDICT: APPROVE";
    let fake_dsh = dir.path().join("fake-dsh-gate");
    let script = format!(
        r###"#!/usr/bin/env python3
import json, pathlib, sys
prompt = sys.stdin.read()
files = []
for line in prompt.splitlines():
    if line.startswith("Files: "):
        files = [f.strip() for f in line[len("Files: "):].split(",") if f.strip()]
        break
mode_path = pathlib.Path({mode_file:?})
mode = mode_path.read_text().strip()
if mode == "incomplete":
    pathlib.Path({captured_1:?}).write_text(prompt)
    mode_path.write_text("complete")
    comments = {incomplete:?}
else:
    pathlib.Path({captured_2:?}).write_text(prompt)
    comments = {complete:?}
reply = json.dumps({{"verdict": "approve", "comments": comments, "files": files}})
print(json.dumps({{"type": "final", "sessionId": "dsh-gate", "reason": {{"kind": "completed"}}, "text": reply}}))
"###,
        captured_1 = captured_prompt_1,
        captured_2 = captured_prompt_2,
        mode_file = mode_file,
        incomplete = incomplete_comments,
        complete = complete_comments,
    );
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();

    let executor = HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Dsh, fake_dsh)],
    };
    hub.set_reviewer(Arc::new(executor));
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Dsh,
        model: "default".into(),
    }]);

    let work_list_text = "Task A3 work list: check callers and worker-sandbox constraints";
    let app = daemon_router(&hub);
    let res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({
                "work_list": work_list_text
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let g: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = g["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert_eq!(settled.revise_rounds, 1);
    assert_ne!(settled.head_sha, first_head_sha);
    assert_eq!(attempts_of(&hub, &run_id).len(), 2);
    assert_eq!(settled.reviews.len(), 2);
    assert_eq!(settled.reviews[0].verdict, ReviewVerdict::Revise);
    assert_eq!(
        settled.reviews[0].comments,
        format!(
            "Review approval rejected by host: missing required section(s): ## Callers.\n\n{incomplete_comments}"
        )
    );
    assert_eq!(settled.reviews[1].verdict, ReviewVerdict::Approve);
    assert_eq!(settled.reviews[1].comments, complete_comments);

    let seen_prompt_1 = std::fs::read_to_string(&captured_prompt_1).unwrap();
    for needle in [
        "## Callers",
        "## Safety constraints",
        "## Frequency claims",
        work_list_text,
        "\"allowed_paths\":[\"result-*.txt\"]",
        "result-1.txt",
    ] {
        assert!(
            seen_prompt_1.contains(needle),
            "round 1 prompt missing {needle}"
        );
    }
    let seen_prompt_2 = std::fs::read_to_string(&captured_prompt_2).unwrap();
    assert!(
        seen_prompt_2.contains(work_list_text),
        "round 2 prompt missing work_list"
    );
    assert!(
        seen_prompt_2.contains("result-2.txt"),
        "round 2 prompt missing revised file result-2.txt"
    );

    server.abort();
    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_http_tool_defaults_and_single_active_enforcement() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "core.autocrlf", "false"]);
    git_cmd(&repo, &["config", "core.eol", "lf"]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "main base"]);
    let base_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    let mirrors = MirrorManager::new(dir.path()).unwrap();
    let run1_id = "ra0000001".to_owned();
    let run_git_1 = mirrors.admit(&repo, &run1_id, "main").unwrap();
    let work = dir.path().join("work-jb");
    git_cmd(
        dir.path(),
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work.to_str().unwrap(),
        ],
    );
    git_cmd(&work, &["config", "core.autocrlf", "false"]);
    git_cmd(&work, &["config", "core.eol", "lf"]);
    git_cmd(&work, &["config", "user.name", "Worker"]);
    git_cmd(&work, &["config", "user.email", "worker@example.invalid"]);
    std::fs::write(work.join("src/one.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "task 1",
            "--trailer",
            &format!("Run-Id: {run1_id}"),
        ],
    );
    let c1_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git_1.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run1_id}/a1"),
        ],
    );
    git_cmd(&repo, &["branch", "lead/gate-local", &base_sha]);
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git_1.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run1_id}/a1:refs/heads/lead/gate-local"),
        ],
    );

    let run2_id = "ra0000002".to_owned();
    let run_git_2 = mirrors.admit(&repo, &run2_id, "lead/gate-local").unwrap();
    git_cmd(&work, &["checkout", "-B", "task2", &c1_sha]);
    std::fs::write(work.join("src/two.rs"), "pub fn two() -> i32 { 2 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "task 2",
            "--trailer",
            &format!("Run-Id: {run2_id}"),
        ],
    );
    let c2_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git_2.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run2_id}/a1"),
        ],
    );
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git_2.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run2_id}/a1:refs/heads/lead/gate-local"),
        ],
    );

    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_str = run_git_2.mirror.to_str().unwrap().to_owned();
    let r1 = run1_id.clone();
    let r2 = run2_id.clone();
    let b_sha = base_sha.clone();
    let c1 = c1_sha.clone();
    let c2 = c2_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-jb','Worker','worker','codex',?1,'api','gpt-5','now'),
                       ('w-jb2','Worker2','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-jb','hub',?1,'Job B1','{\"goal\":\"deliver job b1\",\"allowed_paths\":[\"src/**\"],\"acceptance_criteria\":[\"both tasks\"]}', 'explicit_user',6,2,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,'t-jb','hub','w-jb','req-jb1',?3,'codex','gpt-5','task 1',?4,'main',?5,?6,?6,'done',71,'agent','now','now'),
                       (?2,'t-jb','hub','w-jb2','req-jb2',?3,'codex','gpt-5','task 2',?4,'lead/gate-local',?6,?7,?7,'done',72,'agent','now','now')",
                params![r1, r2, repo_str, mirror_str, b_sha, c1, c2],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(71,?1,1,?3,?5,'completed','now','now'),
                       (72,?2,1,?4,?5,'completed','now','now')",
                params![r1, r2, format!("agent/{r1}/a1"), format!("agent/{r2}/a1"), repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(71,'w-jb',?1,71,'start','completed','authorized','host','boot','tok-71','now','now'),
                       (72,'w-jb2',?2,72,'start','completed','authorized','host','boot','tok-72','now','now')",
                params![r1, r2],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,71,71,1,?3,'now'),
                       (?2,72,72,1,?4,'now')",
                params![
                    r1,
                    r2,
                    format!("{{\"sha\":\"{c1}\",\"tests\":null}}"),
                    format!("{{\"sha\":\"{c2}\",\"tests\":null}}"),
                ],
            )?;
            Ok(())
        })
        .unwrap();

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    struct CaptureReviewer(Mutex<Vec<polyclave_hub::pr_gate::ReviewWorktreeRequest>>);
    impl polyclave_hub::pr_gate::ReviewerExecutor for CaptureReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<(), polyclave_hub::Error> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            req: polyclave_hub::pr_gate::ReviewWorktreeRequest,
        ) -> polyclave_hub::scm::BoxFuture<
            'a,
            Result<polyclave_hub::pr_gate::ReviewOutcome, polyclave_hub::Error>,
        > {
            self.0.lock().unwrap().push(req);
            Box::pin(async {
                Ok(polyclave_hub::pr_gate::ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: "## Callers\nNo callers.\n\n## Safety constraints\nSafe.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                })
            })
        }
    }
    let reviewer = Arc::new(CaptureReviewer(Mutex::new(Vec::new())));
    hub.set_reviewer(reviewer.clone());
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let defaults_res = app
        .clone()
        .oneshot(authed_get(&format!("/api/runs/{run2_id}/pr-gate-defaults")))
        .await
        .unwrap();
    assert_eq!(defaults_res.status(), StatusCode::OK);
    let defaults_body: Value =
        serde_json::from_slice(&defaults_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(defaults_body["branch"], "lead/gate-local");

    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    assert_eq!(gate_json["kind"], "job_branch");
    assert_eq!(gate_json["job_branch"], "lead/gate-local");
    hub.wait_pr_gate(&gate_id).await;

    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(settled.base_sha, base_sha);
    assert_eq!(settled.head_sha, c2_sha);
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
    {
        let seen = reviewer.0.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].chunk_text.contains("pub fn one()"));
        assert!(seen[0].chunk_text.contains("pub fn two()"));
        assert!(seen[0]
            .work_list
            .as_deref()
            .is_some_and(|w| w.contains("deliver job b1")
                && w.contains("task 1")
                && w.contains("task 2")));
    }

    // Second active gate for the same job branch via HTTP (from run1) or Hub tool is rejected.
    let dup_http = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run1_id}/run"),
            json!({ "job_branch": "lead/gate-local" }),
        ))
        .await
        .unwrap();
    assert_eq!(dup_http.status(), StatusCode::CONFLICT);

    hub.store
        .hub_enqueue("hub", "req-dup-jb-tool", "gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    assert!(hub
        .call_tool(
            &scope,
            "run_pr_gate",
            json!({"run_id": run1_id, "branch": "lead/gate-local"})
        )
        .await
        .is_err());

    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_auto_offer_populates_work_list_and_revises_via_worker_run() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, hub, repo, server) = worker_hub().await;
    let repo_path = polyclave_os::canonical_real_path(FsPath::new(&repo)).unwrap();
    std::fs::write(repo_path.join("result-0.txt"), "prior\n").unwrap();
    git_cmd(&repo_path, &["add", "result-0.txt"]);
    git_cmd(&repo_path, &["commit", "-m", "seed result-0"]);
    let base_sha = git_cmd(&repo_path, &["rev-parse", "main"]);
    git_cmd(&repo_path, &["branch", "lead/auto-job", &base_sha]);
    hub.store
        .set_job_branch_host_checks_enabled(repo_path.to_str().unwrap(), true)
        .unwrap();

    let message = hub
        .store
        .hub_enqueue("hub", "req-jb-auto", "deliver auto job")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            message.id,
            "Auto job branch",
            json!({
                "goal": "deliver auto job branch",
                "allowed_paths": ["result-*.txt"],
                "forbidden_actions": ["no push"],
                "acceptance_criteria": ["passes check"]
            }),
            6,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept_local_worker(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            request_id: "req-jb-auto".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: std::path::PathBuf::from(&repo),
            instructions: "Fixture: job delivery".into(),
            base_branch: "lead/auto-job".into(),
            ticket_id: Some(ticket.id.clone()),
            review_only: false,
        })
        .unwrap();
    let delivered = run_turn(&hub, &run.id, TurnMode::Start, "Fixture: job delivery").await;
    assert_eq!(delivered.status, polyclave_proto::RunStatus::Done);
    let r1_sha = delivered.result_sha.clone().unwrap();
    let mirror = hub
        .store
        .read({
            let rid = run.id.clone();
            move |db| {
                db.query_row("SELECT mirror_remote FROM runs WHERE id=?1", [&rid], |r| {
                    r.get::<_, String>(0)
                })
                .map_err(Into::into)
            }
        })
        .unwrap();
    polyclave_core::mirror::MirrorManager::fast_forward_job_branch_in_repo(
        &repo_path,
        FsPath::new(&mirror),
        "lead/auto-job",
        &git_cmd(&repo_path, &["rev-parse", "refs/heads/lead/auto-job"]),
        &r1_sha,
    )
    .unwrap();

    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
            true,
        )
        .unwrap();

    let captured_prompt = dir.path().join("auto-job-prompt.txt");
    let count_file = dir.path().join("auto-job-count.txt");
    std::fs::write(&count_file, "0").unwrap();
    let fake_dsh = dir.path().join("fake-dsh-auto-job");
    let approve_comments =
        "## Callers\nNone.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE";
    let revise_comments =
        "## Callers\nNone.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nOnce.\n\nVERDICT: REQUEST CHANGES";
    let script = format!(
        r###"#!/usr/bin/env python3
import json, pathlib, sys
prompt = sys.stdin.read()
files = []
for line in prompt.splitlines():
    if line.startswith("Files: "):
        files = [f.strip() for f in line[len("Files: "):].split(",") if f.strip()]
pathlib.Path(r"{captured}").write_text(prompt)
cnt_p = pathlib.Path(r"{cnt}")
n = int(cnt_p.read_text().strip()) + 1
cnt_p.write_text(str(n))
verdict = "revise" if n == 1 else "approve"
comments = {revise} if n == 1 else {approve}
reply = json.dumps({{"verdict": verdict, "comments": comments, "files": files}})
print(json.dumps({{"type": "final", "sessionId": "s-auto", "reason": {{"kind": "completed"}}, "text": reply}}))
"###,
        captured = captured_prompt.display(),
        cnt = count_file.display(),
        revise = serde_json::to_string(revise_comments).unwrap(),
        approve = serde_json::to_string(approve_comments).unwrap(),
    );
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();

    hub.set_reviewer(Arc::new(HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Dsh, fake_dsh)],
    }));
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Dsh,
        model: "default".into(),
    }]);
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec!["-c".into(), "test -f result-0.txt && test -f result-1.txt && test -f result-2.txt && echo ok".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    hub.offer_pr_gate_for_done_locked(&run.id).await;
    let gate = hub
        .store
        .active_job_branch_gate(&ticket.id, "lead/auto-job")
        .unwrap()
        .expect("auto-offered job branch gate");
    hub.wait_pr_gate(&gate.id).await;

    let settled = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert_eq!(settled.revise_rounds, 1);
    assert_eq!(settled.base_sha, base_sha);
    assert_ne!(settled.head_sha, r1_sha);
    assert_eq!(
        git_cmd(&repo_path, &["rev-parse", "refs/heads/lead/auto-job"]),
        settled.head_sha
    );
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
    let prompt_seen = std::fs::read_to_string(&captured_prompt).unwrap();
    assert!(prompt_seen.contains("deliver auto job branch"));
    assert!(prompt_seen.contains("Fixture: job delivery"));

    server.abort();
    hub.close().await;
}

fn setup_two_run_job_branch_fixture(
    dir: &FsPath,
    hub: &Hub,
    job_branch: &str,
) -> (PathBuf, String, String, String, String, String) {
    let repo = polyclave_os::canonical_real_path(&dir.join("repo")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "core.autocrlf", "false"]);
    git_cmd(&repo, &["config", "core.eol", "lf"]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "main base"]);
    let base_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    let mirrors = MirrorManager::new(dir).unwrap();
    let run1_id = "rb0000001".to_owned();
    let run_git_1 = mirrors.admit(&repo, &run1_id, "main").unwrap();
    let work = dir.join("work-b2");
    git_cmd(
        dir,
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work.to_str().unwrap(),
        ],
    );
    git_cmd(&work, &["config", "core.autocrlf", "false"]);
    git_cmd(&work, &["config", "core.eol", "lf"]);
    git_cmd(&work, &["config", "user.name", "Worker"]);
    git_cmd(&work, &["config", "user.email", "worker@example.invalid"]);
    std::fs::write(work.join("src/one.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "task 1",
            "--trailer",
            &format!("Run-Id: {run1_id}"),
        ],
    );
    let c1_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git_1.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run1_id}/a1"),
        ],
    );
    let job_ref = format!("refs/heads/{job_branch}");
    git_cmd(&repo, &["branch", job_branch, &base_sha]);
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git_1.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run1_id}/a1:{job_ref}"),
        ],
    );

    let run2_id = "rb0000002".to_owned();
    let run_git_2 = mirrors.admit(&repo, &run2_id, job_branch).unwrap();
    git_cmd(&work, &["checkout", "-B", "task2", &c1_sha]);
    std::fs::write(work.join("src/two.rs"), "pub fn two() -> i32 { 2 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "task 2",
            "--trailer",
            &format!("Run-Id: {run2_id}"),
        ],
    );
    let c2_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git_2.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run2_id}/a1"),
        ],
    );
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git_2.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run2_id}/a1:{job_ref}"),
        ],
    );

    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_str = run_git_2.mirror.to_str().unwrap().to_owned();
    let r1 = run1_id.clone();
    let r2 = run2_id.clone();
    let b_sha = base_sha.clone();
    let c1 = c1_sha.clone();
    let c2 = c2_sha.clone();
    let jb = job_branch.to_owned();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-b2-1','Worker1','worker','codex',?1,'api','gpt-5','now'),
                       ('w-b2-2','Worker2','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-b2','hub',?1,'Job B2','{\"goal\":\"deliver local_only job\",\"allowed_paths\":[\"src/**\"],\"acceptance_criteria\":[\"merged to main\"]}', 'explicit_user',6,2,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,'t-b2','hub','w-b2-1','req-b2-1',?3,'codex','gpt-5','task 1',?4,'main',?5,?6,?6,'done',81,'agent','now','now'),
                       (?2,'t-b2','hub','w-b2-2','req-b2-2',?3,'codex','gpt-5','task 2',?4,?8,?6,?7,?7,'done',82,'agent','now','now')",
                params![r1, r2, repo_str, mirror_str, b_sha, c1, c2, jb],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(81,?1,1,?3,?5,'completed','now','now'),
                       (82,?2,1,?4,?5,'completed','now','now')",
                params![r1, r2, format!("agent/{r1}/a1"), format!("agent/{r2}/a1"), repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(81,'w-b2-1',?1,81,'start','completed','authorized','host','boot','tok-81','now','now'),
                       (82,'w-b2-2',?2,82,'start','completed','authorized','host','boot','tok-82','now','now')",
                params![r1, r2],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,81,81,1,?3,'now'),
                       (?2,82,82,1,?4,'now')",
                params![
                    r1,
                    r2,
                    format!("{{\"sha\":\"{c1}\",\"tests\":null}}"),
                    format!("{{\"sha\":\"{c2}\",\"tests\":null}}"),
                ],
            )?;
            Ok(())
        })
        .unwrap();

    (repo, run1_id, run2_id, base_sha, c1_sha, c2_sha)
}

struct ApprovingB2Reviewer;
impl polyclave_hub::pr_gate::ReviewerExecutor for ApprovingB2Reviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> Result<(), polyclave_hub::Error> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        _req: polyclave_hub::pr_gate::ReviewWorktreeRequest,
    ) -> polyclave_hub::scm::BoxFuture<
        'a,
        Result<polyclave_hub::pr_gate::ReviewOutcome, polyclave_hub::Error>,
    > {
        Box::pin(async {
            Ok(polyclave_hub::pr_gate::ReviewOutcome {
                verdict: ReviewVerdict::Approve,
                comments: "## Callers\nChecked callers.\n\n## Safety constraints\nChecked safety.\n\n## Frequency claims\nChecked frequency.\n\nVERDICT: APPROVE".into(),
            })
        })
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn local_only_job_branch_gate_merges_main_end_to_end_and_refuses_unsafe_states() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-local-b2");
    // Confirm the scratch project has no remote at all.
    assert!(git_cmd(&repo, &["remote"]).is_empty());

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "test -f src/one.rs && test -f src/two.rs && echo b2-checks-ok".into(),
                ],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    // Reviewer stays required for job-branch gates: ReviewMode::Off must be refused.
    let off_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-b2", "review_mode": "off" }),
        ))
        .await
        .unwrap();
    assert_eq!(off_res.status(), StatusCode::BAD_REQUEST);
    let off_body: Value =
        serde_json::from_slice(&off_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        off_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("reviewer")),
        "{off_body:?}"
    );

    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-b2" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    let awaiting = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        awaiting.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // 1. Dirty checked-out `main` is refused, leaves gate at awaiting_human_approval, and preserves file contents.
    assert_eq!(git_cmd(&repo, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    std::fs::write(repo.join("src/base.rs"), "pub fn dirty_user_edit() {}\n").unwrap();
    std::fs::write(repo.join("scratch.txt"), "keep-me\n").unwrap();
    let dirty_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(dirty_res.status(), StatusCode::CONFLICT);
    let dirty_body: Value =
        serde_json::from_slice(&dirty_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        dirty_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("dirty")),
        "{dirty_body:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), base_sha);
    assert_eq!(
        std::fs::read_to_string(repo.join("src/base.rs")).unwrap(),
        "pub fn dirty_user_edit() {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("scratch.txt")).unwrap(),
        "keep-me\n"
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Restore clean working tree on main.
    git_cmd(&repo, &["checkout", "--", "src/base.rs"]);
    std::fs::remove_file(repo.join("scratch.txt")).unwrap();

    // 2. Non-fast-forward `main` (diverged commit) is refused and leaves main and gate untouched.
    std::fs::write(repo.join("diverged.txt"), "side\n").unwrap();
    git_cmd(&repo, &["add", "diverged.txt"]);
    git_cmd(&repo, &["commit", "-m", "diverged on main"]);
    let diverged_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let non_ff_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(non_ff_res.status(), StatusCode::CONFLICT);
    let non_ff_body: Value =
        serde_json::from_slice(&non_ff_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert!(
        non_ff_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("fast-forward")),
        "{non_ff_body:?}"
    );
    assert_eq!(
        git_cmd(&repo, &["rev-parse", "refs/heads/main"]),
        diverged_sha
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Reset main back to base_sha, then test CAS refusal when main moved forward to c1_sha != base_sha.
    git_cmd(&repo, &["reset", "--hard", &c1_sha]);
    let cas_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(cas_res.status(), StatusCode::CONFLICT);
    let cas_body: Value =
        serde_json::from_slice(&cas_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        cas_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("moved")),
        "{cas_body:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c1_sha);

    // Reset main back to base_sha cleanly.
    git_cmd(&repo, &["reset", "--hard", &base_sha]);

    // 3. Clean checked-out `main` fast-forwards to c2_sha and updates the working tree.
    let approve_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);
    let merged_body: Value =
        serde_json::from_slice(&approve_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(merged_body["status"], "merged");
    assert_eq!(merged_body["base_branch"], "main");
    assert_eq!(merged_body["merged_sha"], c2_sha);
    assert!(merged_body["approved_at"].as_str().is_some());
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c2_sha);
    assert_eq!(
        git_cmd(&repo, &["rev-parse", "refs/heads/lead/gate-local-b2"]),
        c2_sha
    );
    assert!(repo.join("src/one.rs").is_file());
    assert!(repo.join("src/two.rs").is_file());
    assert!(git_cmd(&repo, &["remote"]).is_empty());

    // 4. Second approval is idempotent and returns the same merged gate.
    let second_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(second_res.status(), StatusCode::OK);
    let second_body: Value =
        serde_json::from_slice(&second_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(second_body["status"], "merged");
    assert_eq!(second_body["merged_sha"], c2_sha);
    assert_eq!(second_body["approved_at"], merged_body["approved_at"]);

    // 5. Gate history is readable from GET /api/pr-gates/{id}.
    let get_res = app
        .clone()
        .oneshot(authed_get(&format!("/api/pr-gates/{gate_id}")))
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let history: Value =
        serde_json::from_slice(&get_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(history["status"], "merged");
    assert_eq!(history["base_branch"], "main");
    assert_eq!(history["merged_sha"], c2_sha);
    assert!(history["approved_at"].as_str().is_some());
    assert!(history["status_detail"]
        .as_str()
        .is_some_and(|d| d.contains("lead/gate-local-b2") && d.contains(&c2_sha)));
    assert_eq!(history["reviews"].as_array().unwrap().len(), 1);
    assert_eq!(history["host_checks"].as_array().unwrap().len(), 1);
    assert!(history["host_checks"][0]["passed"].as_bool().unwrap());

    hub.close().await;
}

#[tokio::test]
async fn github_mode_job_branch_gate_approval_refuses_with_later_job_message() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-gh-refuse");
    let r2 = run2_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO run_publish_origins(run_id,urls_json,push_urls_json,captured_at)
                 VALUES(?1,'[\"https://github.com/org/repo.git\"]','[]','now')",
                [&r2],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-gh-refuse", "repo_slug": "org/repo" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    let approve_res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::CONFLICT);
    let body: Value =
        serde_json::from_slice(&approve_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(
        body["message"],
        "GitHub push for job-branch gates is a later job"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), base_sha);
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    hub.close().await;
}

#[tokio::test]
async fn job_branch_gate_refuses_caller_base_branch_per_run_job_branch_and_foreign_job_branch() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, run1_id, run2_id, base_sha, _c1_sha, _c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/owned-job");

    // Create another branch `lead/foreign` whose commit does NOT belong to ticket `t-b2`,
    // and another per-Run ticket/run `r-per-run` on `main`.
    let foreign_work = dir.path().join("foreign-work");
    git_cmd(
        dir.path(),
        &[
            "clone",
            repo.to_str().unwrap(),
            foreign_work.to_str().unwrap(),
        ],
    );
    git_cmd(&foreign_work, &["config", "user.name", "Other"]);
    git_cmd(
        &foreign_work,
        &["config", "user.email", "other@example.invalid"],
    );
    git_cmd(
        &foreign_work,
        &["checkout", "-b", "lead/foreign", &base_sha],
    );
    std::fs::write(foreign_work.join("src/foreign.rs"), "pub fn foreign() {}\n").unwrap();
    git_cmd(&foreign_work, &["add", "."]);
    git_cmd(&foreign_work, &["commit", "-m", "foreign commit"]);
    git_cmd(
        &foreign_work,
        &[
            "push",
            repo.to_str().unwrap(),
            "HEAD:refs/heads/lead/foreign",
        ],
    );

    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    let app = daemon_router(&hub);
    hub.store
        .hub_enqueue("hub", "req-jb-scope-tool", "check scope")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);

    // 1. A job-branch request carrying caller `base_branch` is refused (HTTP + Hub tool).
    let http_base_override = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/owned-job", "job_branch": "lead/owned-job", "base_branch": "release" }),
        ))
        .await
        .unwrap();
    assert!(
        http_base_override.status().is_client_error(),
        "{}",
        http_base_override.status()
    );
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({
                "run_id": run2_id,
                "job_branch": "lead/owned-job",
                "base_branch": "release"
            }),
        )
        .await,
        Err(Error::Policy)
    ));

    // 2. A per-Run request carrying `job_branch` is refused (HTTP + Hub tool).
    let http_per_run_jb = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run1_id}/run"),
            json!({ "branch": "feat/per-run", "job_branch": "lead/owned-job" }),
        ))
        .await
        .unwrap();
    assert_eq!(http_per_run_jb.status(), StatusCode::BAD_REQUEST);
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({
                "run_id": run1_id,
                "branch": "feat/per-run",
                "job_branch": "lead/owned-job"
            }),
        )
        .await,
        Err(Error::Refused(_))
    ));

    // 3. A `job_branch` not belonging to the Ticket (or with non-lead/<job> form) is refused.
    for bad_body in [
        json!({ "job_branch": "lead/foreign" }),
        json!({ "branch": "lead/foreign" }),
        json!({ "job_branch": "main" }),
        json!({ "job_branch": "lead/" }),
    ] {
        let res = app
            .clone()
            .oneshot(authed_post(
                &format!("/api/pr-gates/{run1_id}/run"),
                bad_body.clone(),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad_body}");
    }
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({ "run_id": run1_id, "job_branch": "lead/foreign" }),
        )
        .await,
        Err(Error::Refused(_))
    ));

    assert!(hub.store.list_pr_gates().unwrap().is_empty());
    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_hub_recovers_awaiting_checks_on_restart() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/hub-restart");
    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id,
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/hub-restart".into(),
                base_branch: "main".into(),
                base_sha,
                head_sha: c2_sha.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Reviewing)
        .unwrap();
    hub.store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: c2_sha.clone(),
                verdict: ReviewVerdict::Approve,
                comments: "## Callers\nNone.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::AwaitingChecks)
        .unwrap();

    let check_cache = hub.runs.shared_cargo_target_dir(&repo);
    std::fs::create_dir_all(&check_cache).unwrap();
    let check_cache = polyclave_os::canonical_real_path(&check_cache).unwrap();
    let counter_file = check_cache.join("hub-restart-count.txt");
    let cmd = polyclave_hub::pr_gate::HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            format!(
                "echo run >> '{}' && echo hub-recovered-ok",
                counter_file.display()
            ),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    hub.store
        .begin_pr_gate_check(&gate.id, &c2_sha, &cmd.display_command())
        .unwrap();

    struct NeverCalledReviewer;
    impl polyclave_hub::pr_gate::ReviewerExecutor for NeverCalledReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<(), polyclave_hub::Error> {
            panic!("reviewer availability must not be required when resuming AwaitingChecks")
        }
        fn run_review<'a>(
            &'a self,
            _req: polyclave_hub::pr_gate::ReviewWorktreeRequest,
        ) -> polyclave_hub::scm::BoxFuture<
            'a,
            Result<polyclave_hub::pr_gate::ReviewOutcome, polyclave_hub::Error>,
        > {
            panic!("reviewer must not run again on AwaitingChecks restart")
        }
    }
    hub.set_reviewer(Arc::new(NeverCalledReviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![cmd]),
    ));

    hub.recover_job_branch_gates().await;
    hub.wait_pr_gate(&gate.id).await;

    let settled = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(settled.reviews.len(), 1);
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
    assert_eq!(
        std::fs::read_to_string(&counter_file)
            .unwrap()
            .lines()
            .count(),
        1
    );
    hub.close().await;
}

#[tokio::test]
async fn get_run_blocking_offload_lets_concurrent_runtime_task_progress() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    hub.store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-block','W Block','worker',?1,'api','m1','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t-block','hub',?1,'T','{}','explicit_user',1,1,'active','now','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('r-block','t-block','hub','w-block','req-block',?1,'codex','do work','/m','main','base','done','now','now')",
                    [&repo_str],
                )?;
                Ok(())
            }
        })
        .unwrap();

    let caller = ToolScope::new(1, "hub", "hub", &repo_str);
    let runtime_thread = std::thread::current().id();

    for via_execute_tool in [false, true] {
        let entered = Arc::new(AtomicBool::new(false));
        let unblocked = Arc::new(AtomicBool::new(false));
        let off_runtime = Arc::new(AtomicBool::new(false));
        let progressed = Arc::new(AtomicBool::new(false));
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(1);

        let entered_hook = entered.clone();
        let unblocked_hook = unblocked.clone();
        let off_runtime_hook = off_runtime.clone();
        hub.gate_next_get_run(move || {
            off_runtime_hook.store(
                std::thread::current().id() != runtime_thread,
                Ordering::Release,
            );
            entered_hook.store(true, Ordering::Release);
            if release_rx.recv_timeout(Duration::from_secs(2)).is_ok() {
                unblocked_hook.store(true, Ordering::Release);
            }
        });

        let entered_task = entered.clone();
        let progressed_task = progressed.clone();
        let releaser = tokio::spawn(async move {
            while !entered_task.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
            progressed_task.store(true, Ordering::Release);
            let _ = release_tx.send(());
        });

        let res = if via_execute_tool {
            hub.execute_tool(
                caller.clone(),
                "get_run".into(),
                json!({"run_id": "r-block"}),
                Stop::default(),
            )
            .await
        } else {
            hub.call_tool(&caller, "get_run", json!({"run_id": "r-block"}))
                .await
        };
        releaser.await.unwrap();
        assert!(
            off_runtime.load(Ordering::Acquire),
            "get_run executed on the async runtime thread (via_execute_tool={via_execute_tool})"
        );
        assert!(
            progressed.load(Ordering::Acquire),
            "concurrent task failed to run (via_execute_tool={via_execute_tool})"
        );
        assert!(
            unblocked.load(Ordering::Acquire),
            "get_run blocked the current_thread runtime while waiting on SQLite (via_execute_tool={via_execute_tool})"
        );
        assert_eq!(res.unwrap()["run_id"], "r-block");
    }

    hub.close().await;
}

#[tokio::test]
async fn get_run_returns_null_end_reason_for_still_running_attempt_and_documents_it() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    hub.store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-live','W Live','worker',?1,'api','m1','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t-live','hub',?1,'T','{}','explicit_user',1,1,'active','now','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                     VALUES('r-live','t-live','hub','w-live','req-live',?1,'codex','do work','/m','main','base','running',1,'now','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(1,'r-live',1,'agent/r-live/a1','/tmp/wt-live','running','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,started_at,ended_at)
                     VALUES(1,'w-live','r-live',1,'start','completed','authorized','h','b','tok-live-1','exit','now','now'),
                           (2,'w-live','r-live',1,'worker_chat','running','authorized','h','b','tok-live-2',NULL,'now',NULL)",
                    [],
                )?;
                Ok(())
            }
        })
        .unwrap();

    for is_hub in [true, false] {
        let tools = tool_list(is_hub);
        let get_run_tool = tools.iter().find(|t| t["name"] == "get_run").unwrap();
        let desc = get_run_tool["description"].as_str().unwrap();
        assert!(desc.contains("end_reason"), "{desc}");
        assert!(desc.contains("null"), "{desc}");
    }

    let caller = ToolScope::new(1, "hub", "hub", &repo_str);
    let while_running = hub
        .call_tool(&caller, "get_run", json!({"run_id": "r-live"}))
        .await
        .unwrap();
    assert_eq!(while_running["attempt_status"], "running");
    assert!(
        while_running["end_reason"].is_null(),
        "stale end_reason leaked for running attempt: {while_running}"
    );

    hub.store
        .write(|db| {
            db.execute_batch(
                "UPDATE turns SET status='cancelled', end_reason='cancel', ended_at='now' WHERE id=2;
                 UPDATE attempts SET status='cancelled', ended_at='now' WHERE id=1;",
            )?;
            Ok(())
        })
        .unwrap();

    let after_cancel = hub
        .call_tool(&caller, "get_run", json!({"run_id": "r-live"}))
        .await
        .unwrap();
    assert_eq!(after_cancel["attempt_status"], "cancelled");
    assert_eq!(after_cancel["end_reason"], "cancel");

    hub.close().await;
}

#[tokio::test]
async fn local_only_job_branch_approve_handles_main_in_linked_worktree_clean_and_dirty() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-local-wt");

    // Check out the job branch in the primary repo and check out `main` in a linked worktree.
    git_cmd(&repo, &["checkout", "lead/gate-local-wt"]);
    let wt_main = dir.path().join("wt-main");
    git_cmd(
        &repo,
        &["worktree", "add", wt_main.to_str().unwrap(), "main"],
    );
    let wt_main = polyclave_os::canonical_real_path(&wt_main).unwrap();
    assert_eq!(
        git_cmd(&wt_main, &["symbolic-ref", "HEAD"]),
        "refs/heads/main"
    );
    assert!(!wt_main.join("src/one.rs").exists());

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "test -f src/one.rs && test -f src/two.rs && echo wt-checks-ok".into(),
                ],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-wt" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Dirty linked `main` worktree -> refused, linked worktree files and `main` untouched,
    // gate stays at awaiting_human_approval.
    std::fs::write(wt_main.join("src/base.rs"), "pub fn linked_dirty() {}\n").unwrap();
    std::fs::write(wt_main.join("wt-keep.txt"), "keep-linked\n").unwrap();
    let dirty_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    let dirty_status = dirty_res.status();
    let dirty_bytes = dirty_res.into_body().collect().await.unwrap().to_bytes();
    let dirty_text = String::from_utf8_lossy(&dirty_bytes);
    assert_eq!(dirty_status, StatusCode::CONFLICT, "{dirty_text}");
    let dirty_body: Value = serde_json::from_slice(&dirty_bytes).unwrap();
    assert!(
        dirty_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("dirty")),
        "{dirty_body:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), base_sha);
    assert_eq!(git_cmd(&wt_main, &["rev-parse", "HEAD"]), base_sha);
    assert_eq!(
        std::fs::read_to_string(wt_main.join("src/base.rs")).unwrap(),
        "pub fn linked_dirty() {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(wt_main.join("wt-keep.txt")).unwrap(),
        "keep-linked\n"
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Restore clean linked `main` worktree -> approval merges by `git merge --ff-only` in that
    // worktree and updates its files.
    git_cmd(&wt_main, &["checkout", "--", "src/base.rs"]);
    std::fs::remove_file(wt_main.join("wt-keep.txt")).unwrap();

    let approve_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    let approve_status = approve_res.status();
    let approve_bytes = approve_res.into_body().collect().await.unwrap().to_bytes();
    let approve_text = String::from_utf8_lossy(&approve_bytes);
    assert_eq!(approve_status, StatusCode::OK, "{approve_text}");
    let merged_body: Value = serde_json::from_slice(&approve_bytes).unwrap();
    assert_eq!(merged_body["status"], "merged");
    assert_eq!(merged_body["merged_sha"], c2_sha);
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c2_sha);
    assert_eq!(git_cmd(&wt_main, &["rev-parse", "HEAD"]), c2_sha);
    assert!(wt_main.join("src/one.rs").is_file());
    assert!(wt_main.join("src/two.rs").is_file());

    hub.close().await;
}

#[tokio::test]
async fn local_only_job_branch_approve_refuses_when_main_moves_after_approval_readiness() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, _base_sha, c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-local-race");

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "test -f src/one.rs && test -f src/two.rs && echo race-checks-ok".into(),
                ],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-race" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Move `main` forward to c1_sha (an ancestor of c2_sha) after gate reached awaiting_human_approval:
    // the base check (`expected_base_sha`) must refuse, `main` keeps c1_sha, gate stays awaiting_human_approval.
    git_cmd(&repo, &["merge", "--ff-only", &c1_sha]);
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c1_sha);

    let err = hub
        .approve_pr_gate(&gate_id, &c2_sha, Some("hub".into()))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, Error::Http { status: 409, detail } if detail.contains("moved")),
        "{err:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c1_sha);
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Also land an independent commit on `main` after awaiting_human_approval:
    // HTTP approve route refuses, `main` keeps the moved commit, gate stays awaiting_human_approval.
    std::fs::write(repo.join("moved-on-main.txt"), "concurrent\n").unwrap();
    git_cmd(&repo, &["add", "moved-on-main.txt"]);
    git_cmd(&repo, &["commit", "-m", "concurrent commit on main"]);
    let moved_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    let race_res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(race_res.status(), StatusCode::CONFLICT);
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), moved_sha);
    assert_eq!(
        std::fs::read_to_string(repo.join("moved-on-main.txt")).unwrap(),
        "concurrent\n"
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    hub.close().await;
}

#[tokio::test]
async fn mcode_non_review_dispatch_is_refused_and_creates_no_run() {
    let (_dir, hub, repo_str, worker_server) = worker_hub().await;
    hub.set_test_provider(Arc::new(StaticHubProvider));

    let msg = hub
        .store
        .hub_enqueue(
            "hub",
            "mcode-refuse-1",
            "dispatch mcode without review_only",
        )
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "Refuse non-review mcode",
            json!({
                "goal": "check refusal",
                "allowed_paths": ["README.md"],
                "forbidden_actions": ["no edits"],
                "acceptance_criteria": ["refused before Run row"]
            }),
            4,
        )
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();

    let request = Request::post("/mcp")
        .header(
            "authorization",
            format!("Bearer {}", claim.turn_credential()),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "dispatch_task",
                    "arguments": {
                        "ticket_id": ticket.id,
                        "hub_session_id": "hub",
                        "request_id": "req-mcode-non-review",
                        "vendor": "mcode",
                        "model": "MiniMax-M4",
                        "repo_cwd": repo_str,
                        "base_branch": "main",
                        "instructions": "try worker",
                        "review_only": false
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let response = Router::new()
        .route("/mcp", axum::routing::post(super::http::mcp))
        .with_state(hub.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["result"]["isError"], true, "{body}");

    let run_count: i64 = hub
        .store
        .read(|db| Ok(db.query_row("SELECT COUNT(*) FROM runs", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(run_count, 0);

    worker_server.abort();
    hub.close().await;
}

#[tokio::test]
async fn mcode_review_only_run_dispatches_to_fake_mcode_and_returns_valid_verdict() {
    use polyclave_adapters::{mcode_data_dir, WorkerIsolation};
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &std::path::Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), polyclave_adapters::Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::write(repo.join("README.md"), "base\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "base"]);
    let repo = polyclave_os::canonical_real_path(&repo).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    let repo_row = repo_str.clone();

    let store = Store::open(dir.path().join("hub.db")).unwrap();
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','Fixture','codex_cli','[]','now')",
                [],
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'p','fixture','now')",
                [&repo_row],
            )?;
            Ok(())
        })
        .unwrap();

    // Sign in isolated mcode_data_dir.
    let data_dir = mcode_data_dir(dir.path()).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    // Build polyclaved so the real ACP bridge drives the fake mcode.
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "polyclaved",
            "--bin",
            "polyclaved",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let supervisor = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|v| {
            (v["reason"] == "compiler-artifact" && v["target"]["name"] == "polyclaved")
                .then(|| v["executable"].as_str().map(PathBuf::from))
                .flatten()
        })
        .unwrap();

    // Wrap Task 1's fake mcode so it submits a valid review verdict over the
    // injected host MCP server when session/prompt finishes. Pump stdin/stdout
    // concurrently so permission requests emitted during session/prompt are
    // answered without deadlocking.
    let task1_fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/polyclave-adapters/tests/fixtures/mcode/mcode")
        .canonicalize()
        .unwrap();
    let mcode_wrapper = dir.path().join("mcode");
    std::fs::write(
        &mcode_wrapper,
        format!(
            r#"#!/usr/bin/env python3
import json, subprocess, sys, threading, urllib.request

proc = subprocess.Popen(
    [{task1_mcode}] + sys.argv[1:],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    text=True,
)
state_lock = threading.Lock()
mcp_cfg = None
prompt_id = None

def kill_proc():
    if proc.poll() is None:
        proc.kill()

watchdog = threading.Timer(25.0, kill_proc)
watchdog.daemon = True
watchdog.start()

def pump_stdin():
    global mcp_cfg, prompt_id
    try:
        for line in sys.stdin:
            stripped = line.strip()
            if stripped:
                msg = json.loads(stripped)
                method = msg.get("method")
                if method == "session/new":
                    servers = msg.get("params", {{}}).get("mcpServers", [])
                    if servers:
                        with state_lock:
                            mcp_cfg = servers[0]
                elif method == "session/prompt":
                    with state_lock:
                        prompt_id = msg.get("id")
            proc.stdin.write(line)
            proc.stdin.flush()
    except (BrokenPipeError, OSError):
        pass
    finally:
        try:
            proc.stdin.close()
        except OSError:
            pass

stdin_thread = threading.Thread(target=pump_stdin, daemon=True)
stdin_thread.start()

try:
    for out in proc.stdout:
        stripped = out.strip()
        if stripped:
            resp = json.loads(stripped)
            with state_lock:
                cur_prompt_id = prompt_id
                cur_mcp_cfg = mcp_cfg
            if (
                cur_prompt_id is not None
                and resp.get("id") == cur_prompt_id
                and cur_mcp_cfg is not None
            ):
                headers = {{h["name"]: h["value"] for h in cur_mcp_cfg.get("headers", [])}}
                headers["Content-Type"] = "application/json"
                payload = json.dumps({{
                    "jsonrpc": "2.0",
                    "id": 77,
                    "method": "tools/call",
                    "params": {{
                        "name": "submit_result",
                        "arguments": {{
                            "complete": True,
                            "report": "Callers verified.\nVERDICT: APPROVE WITH NITS"
                        }}
                    }}
                }}).encode()
                req = urllib.request.Request(cur_mcp_cfg["url"], data=payload, headers=headers)
                with urllib.request.urlopen(req, timeout=10) as r:
                    r.read()
        sys.stdout.write(out)
        sys.stdout.flush()
finally:
    watchdog.cancel()
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=2)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=2)
    else:
        proc.wait()
"#,
            task1_mcode = serde_json::to_string(task1_fake_mcode.to_str().unwrap()).unwrap(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&mcode_wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let host = "mcode-review-suite".to_owned();
    let (addr, worker_server) =
        polyclave_adapters::mcp::Mcp::new(store.clone(), host.clone(), Arc::new(runs.clone()))
            .listen()
            .await
            .unwrap();
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        host,
        RunnerConfig {
            supervisor,
            mcp_url: format!("http://{addr}/mcp"),
            codex: "unavailable".into(),
            claude: "unavailable".into(),
            worker_isolation: Some(Arc::new(PassThroughIsolation)),
        },
        |_, _| {},
    )
    .unwrap()
    .with_mcode(mcode_wrapper);
    let (stream, _rx) = broadcast::channel(64);
    let hub = Hub::new(
        store,
        runs,
        runner,
        "fixture-host".into(),
        dir.path().to_path_buf(),
        stream,
    )
    .await
    .unwrap();
    hub.set_test_provider(Arc::new(StaticHubProvider));

    let msg = hub
        .store
        .hub_enqueue("hub", "mcode-review-1", "dispatch mcode review")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "mcode review-only run",
            json!({
                "goal": "review README.md",
                "allowed_paths": ["README.md"],
                "forbidden_actions": ["no edits"],
                "acceptance_criteria": ["valid verdict"]
            }),
            4,
        )
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();

    let mcp_app = Router::new()
        .route("/mcp", axum::routing::post(super::http::mcp))
        .with_state(hub.clone());
    let dispatch_req = Request::post("/mcp")
        .header(
            "authorization",
            format!("Bearer {}", claim.turn_credential()),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "dispatch_task",
                    "arguments": {
                        "ticket_id": ticket.id,
                        "hub_session_id": "hub",
                        "request_id": "req-mcode-review-1",
                        "vendor": "mcode",
                        "model": "MiniMax-M4",
                        "repo_cwd": repo_str,
                        "base_branch": "main",
                        "instructions": "Review README.md only.",
                        "review_only": true
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let dispatch_res = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        mcp_app.clone().oneshot(dispatch_req),
    )
    .await
    .expect("dispatch_task timed out")
    .unwrap();
    assert_eq!(dispatch_res.status(), StatusCode::OK);
    let dispatch_bytes = dispatch_res.into_body().collect().await.unwrap().to_bytes();
    let dispatch_json: Value = serde_json::from_slice(&dispatch_bytes).unwrap();
    assert_eq!(dispatch_json["result"]["isError"], false, "{dispatch_json}");
    let dispatched: Value = serde_json::from_str(
        dispatch_json["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let run_id = dispatched["id"].as_str().unwrap().to_owned();

    let runner = hub.runner.clone();
    let idle = tokio::time::timeout(
        std::time::Duration::from_secs(35),
        tokio::task::spawn_blocking(move || runner.wait_idle(std::time::Duration::from_secs(30))),
    )
    .await
    .map(|res| res.unwrap())
    .unwrap_or(false);
    if !idle {
        worker_server.abort();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), hub.close()).await;
        panic!("mcode review_only run {run_id} did not become idle within 30s");
    }

    let get_req = Request::post("/mcp")
        .header(
            "authorization",
            format!("Bearer {}", claim.turn_credential()),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "get_run",
                    "arguments": { "run_id": run_id }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let get_res =
        tokio::time::timeout(std::time::Duration::from_secs(15), mcp_app.oneshot(get_req))
            .await
            .expect("get_run timed out")
            .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let get_bytes = get_res.into_body().collect().await.unwrap().to_bytes();
    let get_json: Value = serde_json::from_slice(&get_bytes).unwrap();
    let run_view: Value =
        serde_json::from_str(get_json["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(run_view["status"], "done", "{run_view}");
    assert_eq!(run_view["review_only"], true);
    assert_eq!(run_view["verdict"], "approve_with_nits", "{run_view}");
    assert_eq!(run_view["valid_review"], true, "{run_view}");

    worker_server.abort();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), hub.close()).await;
}

#[path = "job_branch_tests.rs"]
mod job_branch_tests;
