mod common;

#[test]
fn dispatch_rejects_low_state_volume_space_and_accepts_above_threshold() {
    let (temp, manager, request) = common::repository();
    // The runner holds the dunce form (`C:\\...`); `std::fs::canonicalize` adds
    // Windows' verbatim prefix, so the probe would never see the path it expects.
    let state = polyclave_os::canonical_real_path(&temp.path().join("state")).unwrap();
    let runner = TurnRunner::new(
        manager.clone(),
        &state,
        "test".into(),
        RunnerConfig {
            supervisor: "unavailable".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: "unavailable".into(),
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (admitted, _) = manager.accept(request).unwrap();
    assert_eq!(
        manager.min_free_bytes().unwrap(),
        polyclave_core::runner::DEFAULT_MIN_FREE_BYTES
    );
    manager.set_min_free_bytes(100).unwrap();
    let low = runner.clone().with_free_space_probe(move |path| {
        assert_eq!(path, state);
        Ok(99)
    });
    let err = match low.schedule(&admitted.id, TurnMode::Start, "test".into()) {
        Err(err) => err.to_string(),
        Ok(_) => panic!("low disk dispatch was accepted"),
    };
    assert!(err.contains("99") && err.contains("100"), "{err}");
    let high = runner.with_free_space_probe(|_| Ok(101));
    let job = high
        .schedule(&admitted.id, TurnMode::Start, "test".into())
        .unwrap();
    let _ = job.join().unwrap();
}
use common::{git, repository};
use polyclave_adapters::mcp::Mcp;
use polyclave_core::{
    runner::{RunnerConfig, TurnRunner},
    runs::{RunManager, RunRequest},
};
use polyclave_proto::{AgentEvent, RunDto, RunStatus, TurnMode};
use polyclave_store::Error;
use std::{
    io::Read,
    sync::{Arc, Mutex},
    time::Duration,
};

#[cfg(unix)]
#[tokio::test]
async fn codex_worker_rejects_missing_plugin_controls_and_delivers_when_set() {
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    let (tmp, manager, request) = repository();
    let host = "worker-suite".to_owned();
    let (addr, server) = Mcp::new(
        manager.store.clone(),
        host.clone(),
        Arc::new(manager.clone()),
    )
    .listen()
    .await
    .unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let event_log = events.clone();
    let empty_user_codex = tmp.path().join("empty-user-codex");
    std::fs::create_dir_all(&empty_user_codex).unwrap();
    std::fs::write(empty_user_codex.join("auth.json"), "{}").unwrap();
    let status_file = tmp.path().join("codex-contract-status.txt");
    let fake_codex = tmp.path().join("fake-codex-plugins");
    let script = r#"#!/usr/bin/env python3
import json, os, sys, urllib.request

argv = sys.argv[1:]
status_path = os.environ["FAKE_CODEX_STATUS_FILE"]

def fail_before_input(reason):
    with open(status_path, "w", encoding="utf-8") as fh:
        fh.write("rejected_before_stdin:" + reason + "\n")
    sys.stderr.write("missing codex plugin controls: " + reason + "\n")
    sys.exit(42)

if not argv or argv[0] != "exec":
    fail_before_input("expected exec prefix")
if "--" not in argv:
    fail_before_input("missing '--' delimiter")

sep = argv.index("--")
before = argv[:sep]
after = argv[sep + 1:]

for required in ("features.plugins=false", "features.remote_plugin=false"):
    matches = sum(
        1 for i in range(len(before) - 1)
        if before[i] == "-c" and before[i + 1] == required
    )
    if matches != 1:
        fail_before_input(f"{required} count={matches}")

plugin_args = [
    a for a in argv
    if "features.plugins" in a or "features.remote_plugin" in a
]
if len(plugin_args) != 2:
    fail_before_input(f"unexpected plugin args={plugin_args!r}")

if after != ["-"]:
    fail_before_input(f"unexpected post-delimiter args={after!r}")

def config_value(prefix):
    for i in range(len(before) - 1):
        if before[i] == "-c" and before[i + 1].startswith(prefix):
            return before[i + 1][len(prefix):]
    return None

raw_url = config_value("mcp_servers.host.url=")
if not raw_url:
    fail_before_input("missing mcp_servers.host.url")
url = json.loads(raw_url)
if config_value("mcp_servers.host.bearer_token_env_var=") != '"POLYCLAVE_MCP_TOKEN"':
    fail_before_input("missing bearer token env config")
if config_value("sandbox_mode=") != '"workspace-write"':
    fail_before_input("missing workspace-write sandbox")
if config_value("sandbox_workspace_write.network_access=") != "false":
    fail_before_input("missing network_access=false")
if config_value("service_tier=") != '"priority"':
    fail_before_input("missing service_tier=priority")
if config_value("model_reasoning_effort=") != '"high"':
    fail_before_input("missing model_reasoning_effort=high")
if "--model" not in before or before[before.index("--model") + 1] != "fixture-model":
    fail_before_input("missing --model fixture-model")

token = os.environ["POLYCLAVE_MCP_TOKEN"]
prompt = sys.stdin.read()
with open(status_path, "w", encoding="utf-8") as fh:
    fh.write("accepted_after_stdin\n")

run_id = next(l[len("Run: "):] for l in prompt.splitlines() if l.startswith("Run: "))
branch = next(l[len("Attempt branch: "):] for l in prompt.splitlines() if l.startswith("Attempt branch: "))

def rpc(name, arguments):
    req = urllib.request.Request(
        url,
        data=json.dumps({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments},
        }).encode(),
        headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        assert resp.status == 200
        return json.loads(resp.read().decode())

print(json.dumps({"type": "thread.started", "thread_id": "codex-plugin-thread"}), flush=True)
with open("allowed.txt", "w", encoding="utf-8") as fh:
    fh.write("codex plugin-isolated change\n")

staged = rpc("commit_and_stage", {"message": "codex plugin test stage", "paths": ["allowed.txt"]})
assert staged["result"]["isError"] is False, staged
sha = staged["result"]["structuredContent"]["sha"]

receipt = rpc("submit_result", {
    "run_id": run_id,
    "branch": branch,
    "sha": sha,
    "tests": "fake codex plugin check",
    "tests_status": "passed",
})
assert receipt["result"]["isError"] is False, receipt

print(json.dumps({"type": "item.completed", "item": {"type": "agent_message", "text": "staged ok"}}), flush=True)
print(json.dumps({"type": "turn.completed"}), flush=True)
"#;
    let wrapper = tmp.path().join("fake-codex-wrapper");
    let py_script = fake_codex;
    std::fs::write(&py_script, script).unwrap();
    std::fs::set_permissions(&py_script, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexport FAKE_CODEX_STATUS_FILE='{}'\nexec '{}' \"$@\"\n",
            status_file.display(),
            py_script.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    manager
        .store
        .set_codex_service_tier(Some("priority"))
        .unwrap();
    let runner = TurnRunner::new(
        manager.clone(),
        &tmp.path().join("state"),
        host,
        RunnerConfig {
            supervisor: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            mcp_url: format!("http://{addr}/mcp"),
            codex: wrapper,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        move |_, event| event_log.lock().unwrap().push(event),
    )
    .unwrap()
    .with_codex_user_home(empty_user_codex);
    let f = Fixture {
        _temp: tmp,
        manager,
        runner,
        request,
        server,
        events,
        mcp_url: format!("http://{addr}/mcp"),
    };

    let msg = f
        .manager
        .store
        .hub_enqueue("hub", "m-codex-plugins", "stage allowed.txt")
        .unwrap();
    let ticket = f
        .manager
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "Codex plugin isolation scope",
            json!({
                "goal": "edit allowed.txt",
                "allowed_paths": ["allowed.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            2,
        )
        .unwrap();

    let mut req = f.request.clone();
    req.request_id = "codex-plugin-e2e-r1".into();
    req.vendor = polyclave_proto::Vendor::Codex;
    req.model = Some("fixture-model".into());
    req.reasoning_effort = Some(polyclave_proto::ReasoningEffort::High);
    req.instructions = "edit allowed.txt".into();
    req.ticket_id = Some(ticket.id);
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = f
        .runner
        .schedule(&admitted.id, TurnMode::Start, "edit allowed.txt".into())
        .unwrap();
    let result = finished(job).await;
    let status_text = std::fs::read_to_string(&status_file).unwrap_or_default();
    assert_eq!(
        status_text.trim(),
        "accepted_after_stdin",
        "result={result:?}"
    );
    assert_eq!(result.status, RunStatus::Done, "{result:?}");

    let mirror: String = f
        .manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT mirror_remote FROM runs WHERE id=?1",
                [&result.id],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    let tip = git(
        std::path::Path::new(&mirror),
        &["rev-parse", &format!("refs/heads/agent/{}/a1", result.id)],
    );
    assert_eq!(result.result_sha.as_deref(), Some(tip.as_str()));
    assert_eq!(
        git(
            std::path::Path::new(&mirror),
            &["show", &format!("{tip}:allowed.txt")]
        ),
        "codex plugin-isolated change"
    );
    assert!(f.events.lock().unwrap().contains(&AgentEvent::Session {
        id: "codex-plugin-thread".into()
    }));
    assert_cleanup(&f);
}

#[cfg(unix)]
#[tokio::test]
async fn invalid_stored_tier_does_not_block_worker_spawn() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture().await;
    let fake = f._temp.path().join("capture-codex");
    let output = f._temp.path().join("argv");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
            output.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    f.manager
        .store
        .write(|db| {
            db.execute(
                "UPDATE host_codex_settings SET service_tier = ?1 WHERE singleton = 1",
                ["unknown"],
            )?;
            Ok(())
        })
        .unwrap();
    let runner = TurnRunner::new(
        f.manager.clone(),
        &f._temp.path().join("state"),
        "tier-test".into(),
        RunnerConfig {
            supervisor: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: fake,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (admitted, _) = f.manager.accept(f.request.clone()).unwrap();
    let job = runner
        .schedule(&admitted.id, TurnMode::Start, "test".into())
        .unwrap();
    let _ = finished(job).await;
    assert!(!std::fs::read_to_string(output)
        .unwrap()
        .contains("service_tier="));
}

#[cfg(unix)]
#[tokio::test]
async fn codex_tier_is_read_for_each_real_worker_spawn() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture().await;
    let fake = f._temp.path().join("capture-codex");
    let output = f._temp.path().join("argv");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
            output.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let runner = TurnRunner::new(
        f.manager.clone(),
        &f._temp.path().join("state"),
        "tier-test".into(),
        RunnerConfig {
            supervisor: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: fake,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    for (index, tier) in [Some("priority"), None].into_iter().enumerate() {
        f.manager.store.set_codex_service_tier(tier).unwrap();
        let mut request = f.request.clone();
        request.request_id = format!("tier-{index}");
        let (admitted, _) = f.manager.accept(request).unwrap();
        let job = runner
            .schedule(&admitted.id, TurnMode::Start, "test".into())
            .unwrap();
        let _ = finished(job).await;
        let argv = std::fs::read_to_string(&output).unwrap();
        let lines: Vec<_> = argv.lines().collect();
        assert_eq!(
            lines
                .windows(2)
                .filter(|pair| *pair == ["-c", "service_tier=\"priority\""])
                .count(),
            usize::from(tier.is_some())
        );
        if tier.is_none() {
            assert!(!argv.contains("service_tier="));
        }
    }
}

#[cfg(unix)]
struct PassThroughIsolation;
#[cfg(unix)]
impl polyclave_adapters::WorkerIsolation for PassThroughIsolation {
    fn verified_command(
        &self,
        worker: &std::path::Path,
        args: &[std::ffi::OsString],
        _roots: &[std::path::PathBuf],
    ) -> Result<(std::path::PathBuf, Vec<std::ffi::OsString>), polyclave_adapters::Error> {
        Ok((worker.to_path_buf(), args.to_vec()))
    }
}

struct Fixture {
    _temp: tempfile::TempDir,
    manager: RunManager,
    runner: TurnRunner,
    request: RunRequest,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
    events: Arc<Mutex<Vec<AgentEvent>>>,
    #[cfg_attr(not(unix), allow(dead_code))]
    mcp_url: String,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn fixture() -> Fixture {
    let (tmp, manager, request) = repository();
    let host = "worker-suite".to_owned();
    let (addr, server) = Mcp::new(
        manager.store.clone(),
        host.clone(),
        Arc::new(manager.clone()),
    )
    .listen()
    .await
    .unwrap();
    let fake = std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent"));
    let events = Arc::new(Mutex::new(Vec::new()));
    let event_log = events.clone();
    let runner = TurnRunner::new(
        manager.clone(),
        &tmp.path().join("state"),
        host,
        RunnerConfig {
            supervisor: fake.clone(),
            mcp_url: format!("http://{addr}/mcp"),
            codex: fake,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        move |_, event| event_log.lock().unwrap().push(event),
    )
    .unwrap();
    Fixture {
        _temp: tmp,
        manager,
        runner,
        request,
        server,
        events,
        mcp_url: format!("http://{addr}/mcp"),
    }
}

async fn finished(job: std::thread::JoinHandle<Result<RunDto, Error>>) -> RunDto {
    tokio::time::timeout(
        Duration::from_secs(20),
        tokio::task::spawn_blocking(move || job.join().unwrap()),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap()
}
async fn run(f: &Fixture, prompt: &str) -> RunDto {
    let mut req = f.request.clone();
    req.instructions = prompt.into();
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = f
        .runner
        .schedule(&admitted.id, TurnMode::Start, prompt.into())
        .unwrap();
    finished(job).await
}
fn facts(f: &Fixture, id: &str) -> (u32, u32, i32) {
    f.manager.store.read(|db|Ok(db.query_row(
        "SELECT a.corrections,(SELECT count(*) FROM results WHERE run_id=a.run_id AND accepted=1),
            (SELECT COALESCE(exit_code,-1) FROM turns WHERE run_id=a.run_id ORDER BY id DESC LIMIT 1)
         FROM attempts a WHERE run_id=?1 ORDER BY attempt_no DESC LIMIT 1",[id],
         |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)).unwrap()
}
fn assert_cleanup(f: &Fixture) {
    assert!(f
        ._temp
        .path()
        .join("state/tmp")
        .read_dir()
        .unwrap()
        .next()
        .is_none());
    assert!(f._temp.path().join("state/isolated-homes/codex").is_dir());
}

#[tokio::test]
async fn blocked_worker_stops_without_corrections_and_result_can_win() {
    let f = fixture().await;
    let blocked = run(&f, "Fixture: report blocked").await;
    assert_eq!(blocked.status, RunStatus::NeedsReview);
    assert_eq!(
        blocked.detail.as_deref(),
        Some("worker blocked: fixture conflict")
    );
    assert_eq!(facts(&f, &blocked.id).0, 0);
    assert_eq!(
        f.manager
            .evidence_for_run(&blocked)
            .unwrap()
            .blocked_reason
            .as_deref(),
        Some("fixture conflict")
    );
    let f = fixture().await;
    let done = run(&f, "Fixture: report blocked\nFixture: submit after blocked").await;
    assert_eq!(done.status, RunStatus::Done);
    assert_eq!(facts(&f, &done.id).0, 0);
}

#[test]
fn run_reasoning_effort_is_shared_by_cloned_managers_and_rejects_conflicting_replays() {
    use polyclave_proto::ReasoningEffort;
    let (_temp, manager, mut request) = repository();
    request.reasoning_effort = Some(ReasoningEffort::High);
    let (run, created) = manager.accept(request.clone()).unwrap();
    assert!(created);
    let manager = manager.clone();
    let (replayed, created) = manager.accept(request.clone()).unwrap();
    assert_eq!(replayed.id, run.id);
    assert!(!created);
    request.reasoning_effort = Some(ReasoningEffort::Low);
    assert!(matches!(manager.accept(request), Err(Error::ConflictError)));

    let work = manager.begin(&run.id, TurnMode::Start).unwrap();
    assert_eq!(work.reasoning_effort, Some(ReasoningEffort::High));
}

#[tokio::test]
async fn incomplete_receipt_allows_discussion_but_redelivery_needs_authorized_fresh_attempt() {
    use polyclave_core::runs::Resolution;
    let f = fixture().await;
    let first = run(&f, "Fixture complete: false").await;
    assert_eq!(first.status, RunStatus::NeedsReview);
    assert!(matches!(
        f.manager.begin(&first.id, TurnMode::Retry),
        Err(Error::ConflictError)
    ));
    let chat = finished(
        f.runner
            .schedule(
                &first.id,
                TurnMode::WorkerChat,
                "Fixture: discuss receipt".into(),
            )
            .unwrap(),
    )
    .await;
    assert_eq!(facts(&f, &first.id), (0, 1, 0));
    assert_eq!(chat.status, RunStatus::NeedsReview);
    assert_eq!(chat.current_attempt, 1);
    assert_eq!(chat.observed_sha, first.observed_sha);
    assert!(f.manager.r1_verified_sha(&chat).unwrap().is_none());
    assert_eq!(
        f.manager
            .evidence_for_run(&chat)
            .unwrap()
            .worker_claim
            .as_deref(),
        Some("Discussing docs")
    );

    f.manager
        .resolve(&first.id, Resolution::AllowRetry, "finish docs")
        .unwrap();
    let done = finished(
        f.runner
            .schedule(
                &first.id,
                TurnMode::Retry,
                "Fixture: redeliver receipt".into(),
            )
            .unwrap(),
    )
    .await;
    assert_eq!(done.status, RunStatus::Done);
    assert_eq!(done.worker_session_id, first.worker_session_id);
    assert_eq!(done.current_attempt, 2);
    assert_eq!(facts(&f, &first.id), (0, 2, 0));
    assert!(done.result_sha.is_some());
    assert_eq!(f.manager.r1_verified_sha(&done).unwrap(), done.result_sha);
    let original: (String, String, bool) = f.manager.store.read(|db| Ok(db.query_row(
        "SELECT a.status,json_extract(res.payload_json,'$.sha'),json_extract(res.payload_json,'$.complete')
         FROM attempts a JOIN results res ON res.attempt_id=a.id
         WHERE a.run_id=?1 AND a.attempt_no=1 AND res.accepted=1",
        [&first.id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    )?)).unwrap();
    assert_eq!(
        original,
        ("superseded".into(), first.observed_sha.unwrap(), false)
    );
    assert!(matches!(
        f.manager.begin(&done.id, TurnMode::WorkerChat),
        Err(Error::ConflictError)
    ));
}

#[tokio::test]
async fn incomplete_receipt_does_not_grant_an_extra_attempt() {
    use polyclave_core::runs::Resolution;
    let f = fixture().await;
    let run = run(&f, "Fixture complete: false").await;
    let id = run.id.clone();
    f.manager
        .store
        .write(move |db| {
            db.execute("UPDATE runs SET max_attempts=1 WHERE id=?1", [id])?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        f.manager
            .resolve(&run.id, Resolution::AllowRetry, "finish work"),
        Err(Error::BudgetExceededError)
    ));
    assert!(matches!(
        f.manager.begin(&run.id, TurnMode::Retry),
        Err(Error::ConflictError)
    ));
    assert_eq!(f.manager.get(&run.id).unwrap().current_attempt, 1);
    assert_eq!(facts(&f, &run.id), (0, 1, 0));
}

#[tokio::test]
async fn live_settle_respects_worker_completion_receipt() {
    for (prompt, complete) in [
        ("Fixture complete: false", false),
        ("Fixture: completion omitted", true),
        ("Fixture complete: true", true),
    ] {
        let f = fixture().await;
        let result = run(&f, prompt).await;
        let mirror: String = f
            .manager
            .store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT mirror_remote FROM runs WHERE id=?1",
                    [&result.id],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        let tip = git(
            std::path::Path::new(&mirror),
            &["rev-parse", &format!("refs/heads/agent/{}/a1", result.id)],
        );
        assert_eq!(result.observed_sha.as_deref(), Some(tip.as_str()));
        if complete {
            assert_eq!(result.status, RunStatus::Done, "{result:?}");
            assert_eq!(result.result_sha.as_deref(), Some(tip.as_str()));
            assert!(result.accepted_attempt_id.is_some());
        } else {
            assert_eq!(result.status, RunStatus::NeedsReview, "{result:?}");
            assert_eq!(
                result.detail.as_deref(),
                Some("worker reported the work incomplete")
            );
            assert!(result.result_sha.is_none());
            assert!(result.accepted_attempt_id.is_none());
        }
        assert_cleanup(&f);
    }
}

#[tokio::test]
async fn verified_receipt_wins_even_if_the_worker_exits_nonzero() {
    let f = fixture().await;
    let done = run(&f, "Fixture: nonzero after receipt").await;
    assert_eq!(done.status, RunStatus::Done, "{done:?}");
    assert_eq!(facts(&f, &done.id), (0, 1, 19));
    assert_eq!(done.result_sha, done.observed_sha);
    assert_eq!(
        git(
            &f.request.repo_cwd,
            &["rev-parse", &format!("polyclave/{}", done.id)]
        ),
        done.result_sha.unwrap()
    );
    assert!(f
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e,AgentEvent::Session{id} if id=="fixture-thread")));
    assert!(!f
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, AgentEvent::TextDelta { .. })));
    assert_cleanup(&f);
}

#[tokio::test]
async fn unsigned_push_stops_without_correction() {
    let f = fixture().await;
    let r = run(&f, "Fixture: no receipt").await;
    assert_eq!(r.status, RunStatus::NeedsReview);
    assert_eq!(facts(&f, &r.id), (0, 0, 0));
    assert!(r.observed_sha.is_some());
    assert!(r.result_sha.is_none());
    assert_cleanup(&f);
}

#[tokio::test]
async fn branch_advance_after_receipt_is_not_done() {
    let f = fixture().await;
    let r = run(&f, "Fixture: move tip after receipt").await;
    assert_eq!(r.status, RunStatus::NeedsReview);
    assert_eq!(facts(&f, &r.id), (0, 1, 0));
    assert!(r.observed_sha.is_some());
    assert!(r.result_sha.is_none());
    let wrong = "a".repeat(40);
    assert!(matches!(
        f.manager.resolve_seen(
            &r.id,
            polyclave_core::runs::Resolution::Accept,
            "seen stale SHA",
            Some(&wrong)
        ),
        Err(Error::ConflictError)
    ));
    let result = f
        .manager
        .resolve_seen(
            &r.id,
            polyclave_core::runs::Resolution::Accept,
            "seen current SHA",
            r.observed_sha.as_deref(),
        )
        .unwrap();
    assert_eq!(result.status, RunStatus::Done);
    assert_eq!(result.result_sha, r.observed_sha);
}

#[tokio::test]
async fn missing_result_gets_only_two_corrections() {
    let f = fixture().await;
    let r = run(&f, "Fixture: no result").await;
    assert_eq!(r.status, RunStatus::Failed, "{r:?}");
    assert_eq!(facts(&f, &r.id), (2, 0, 0));
    assert!(matches!(
        f.runner
            .schedule(&r.id, TurnMode::WorkerChat, "closed".into()),
        Err(Error::ConflictError)
    ));
    assert_cleanup(&f);
}

#[tokio::test]
async fn success_after_one_correction_stays_on_one_attempt() {
    let f = fixture().await;
    let r = run(&f, "Fixture: first turn asks for correction").await;
    assert_eq!(r.status, RunStatus::Done, "{r:?}");
    assert_eq!(r.current_attempt, 1);
    assert_eq!(facts(&f, &r.id), (1, 1, 0));
}
#[tokio::test]
async fn released_worker_cancels_without_correction_and_removes_only_turn_files() {
    let f = fixture().await;
    let (r, _) = f.manager.accept(f.request.clone()).unwrap();
    let barrier = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = barrier.local_addr().unwrap();
    let job = f
        .runner
        .schedule(
            &r.id,
            TurnMode::Start,
            format!("Fixture barrier: {address}"),
        )
        .unwrap();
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
    let turn = f
        .manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT id FROM turns WHERE run_id=?1 AND phase='authorized'",
                [&r.id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(f.runner.marker(turn).exists());
    assert!(matches!(
        f.runner
            .schedule(&r.id, TurnMode::WorkerChat, "concurrent".into()),
        Err(Error::BusyError)
    ));
    f.runner.cancel(&r.id).unwrap();
    let r = finished(job).await;
    let expected = if polyclave_os::hard_stop_excludes_writers() {
        RunStatus::Interrupted
    } else {
        RunStatus::NeedsReview
    };
    assert_eq!(r.status, expected);
    assert_eq!(facts(&f, &r.id).0, 0);
    assert_cleanup(&f);
}

#[cfg(unix)]
#[tokio::test]
async fn r31_worker_deltas_are_filtered_before_the_event_sink_and_error_ledger() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture().await;
    let fake = f._temp.path().join("diagnostic-fixture");
    // This launch has its own disposable, host-generated turn credential.
    std::fs::write(
        &fake,
        r#"#!/bin/sh
exec python3 -c '
import json, os, sys
sys.stdin.read()
marker = os.environ["POLYCLAVE_MCP_TOKEN"]
for piece in ["normal " + marker[:12], marker[12:] + " diagnostic " + marker[:12]]:
    print(json.dumps({"type":"item.completed","item":{"type":"agent_message","text":piece}}))
# A success frame alone must not release an undecided tail.
print(json.dumps({"type":"turn.completed"}))
sys.stderr.write("diagnostic " + marker[:12])
sys.exit(3)
'
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let events = f.events.clone();
    let runner = TurnRunner::new(
        f.manager.clone(),
        &f._temp.path().join("state"),
        "worker-suite".into(),
        RunnerConfig {
            supervisor: env!("CARGO_BIN_EXE_polyclave-fake-agent").into(),
            codex: fake,
            claude: "unavailable".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            worker_isolation: None,
        },
        move |_, ev| events.lock().unwrap().push(ev),
    )
    .unwrap();
    let (admitted, _) = f.manager.accept(f.request.clone()).unwrap();
    let result = finished(
        runner
            .schedule(&admitted.id, TurnMode::Start, "fixture".into())
            .unwrap(),
    )
    .await;
    let text = f
        .events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(text.contains("normal [redacted] diagnostic"));
    assert!(result
        .detail
        .as_deref()
        .is_some_and(|detail| detail.contains("diagnostic [redacted]")));
    f.manager
        .store
        .read(|db| {
            let leaks: i64 = db.query_row(
                "SELECT count(*) FROM turns t JOIN change_log c
               ON instr(c.payload_json,substr(t.mcp_token,1,12))>0
                  OR instr(?2,substr(t.mcp_token,1,12))>0
             WHERE t.run_id=?1",
                [&admitted.id, &text],
                |r| r.get(0),
            )?;
            assert_eq!(leaks, 0);
            Ok(())
        })
        .unwrap();
}

#[cfg(unix)]
#[derive(Default)]
struct TurnDeltaLog {
    current: Vec<String>,
    turns: Vec<(bool, Vec<String>)>,
}

#[cfg(unix)]
impl TurnDeltaLog {
    fn record(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::TextDelta { text } => self.current.push(text),
            AgentEvent::Finished { success } => {
                let deltas = std::mem::take(&mut self.current);
                self.turns.push((success, deltas));
            }
            AgentEvent::Session { .. } | AgentEvent::ReasoningDelta { .. } => {}
        }
    }

    fn all_text(&self) -> String {
        self.turns
            .iter()
            .flat_map(|(_, deltas)| deltas.iter())
            .chain(self.current.iter())
            .map(String::as_str)
            .collect()
    }
}

#[cfg(unix)]
fn write_redactor_tail_wrapper(
    path: &std::path::Path,
    marker: &str,
    prefix_len: usize,
    emit_success: bool,
    exit_code: i32,
    barrier: Option<std::net::SocketAddr>,
) {
    use std::os::unix::fs::PermissionsExt;
    let barrier_py = match barrier {
        Some(addr) => format!(
            r#"import socket
sock = socket.create_connection(({host:?}, {port}), timeout=10)
sock.sendall(b"ready\n")
sock.settimeout(None)
sock.recv(1)"#,
            host = addr.ip().to_string(),
            port = addr.port(),
        ),
        None => String::new(),
    };
    let success_py = if emit_success {
        r#"print(json.dumps({"type":"turn.completed"}), flush=True)"#
    } else {
        ""
    };
    let script = format!(
        r#"#!/bin/sh
exec python3 -c '
import json, os, sys
sys.stdin.read()
token = os.environ["POLYCLAVE_MCP_TOKEN"]
print(json.dumps({{"type":"item.completed","item":{{"type":"agent_message","text":{marker:?} + token[:{prefix_len}]}}}}), flush=True)
{success_py}
{barrier_py}
sys.exit({exit_code})
'
"#
    );
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
fn turn_tokens(manager: &RunManager, run_id: &str) -> Vec<String> {
    manager
        .store
        .read(|db| {
            let mut stmt =
                db.prepare("SELECT mcp_token FROM turns WHERE run_id = ?1 ORDER BY id")?;
            let rows = stmt
                .query_map([run_id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .unwrap()
}

#[cfg(unix)]
fn assert_no_token_leaks(manager: &RunManager, run_id: &str, text: &str, detail: Option<&str>) {
    let detail = detail.unwrap_or("");
    manager
        .store
        .read(|db| {
            let prefix_leaks: i64 = db.query_row(
                "SELECT count(*) FROM turns t
                 LEFT JOIN change_log c
                   ON instr(c.payload_json, substr(t.mcp_token, 1, 12)) > 0
                 WHERE t.run_id = ?1
                   AND (c.seq IS NOT NULL
                        OR instr(?2, substr(t.mcp_token, 1, 12)) > 0
                        OR instr(?3, substr(t.mcp_token, 1, 12)) > 0)",
                [run_id, text, detail],
                |r| r.get(0),
            )?;
            assert_eq!(prefix_leaks, 0, "turn token prefix leaked for run {run_id}");
            let full_leaks: i64 = db.query_row(
                "SELECT count(*) FROM turns t
                 LEFT JOIN change_log c
                   ON instr(c.payload_json, t.mcp_token) > 0
                 WHERE t.run_id = ?1
                   AND (c.seq IS NOT NULL
                        OR instr(?2, t.mcp_token) > 0
                        OR instr(?3, t.mcp_token) > 0)",
                [run_id, text, detail],
                |r| r.get(0),
            )?;
            assert_eq!(full_leaks, 0, "full turn token leaked for run {run_id}");
            Ok(())
        })
        .unwrap();
}

#[cfg(unix)]
fn redactor_tail_runner(
    manager: &RunManager,
    state: &std::path::Path,
    codex_home: &std::path::Path,
    codex: std::path::PathBuf,
    on_event: impl Fn(AgentEvent) + Send + Sync + 'static,
) -> TurnRunner {
    std::fs::create_dir_all(codex_home).unwrap();
    std::fs::write(codex_home.join("auth.json"), "{}").unwrap();
    TurnRunner::new(
        manager.clone(),
        state,
        "worker-suite".into(),
        RunnerConfig {
            supervisor: env!("CARGO_BIN_EXE_polyclave-fake-agent").into(),
            codex,
            claude: "unavailable".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            worker_isolation: None,
        },
        move |_, ev| on_event(ev),
    )
    .unwrap()
    .with_codex_user_home(codex_home.to_path_buf())
}

#[cfg(unix)]
#[tokio::test]
async fn redactor_tail_releases_token_prefixes_on_clean_completion() {
    let marker = "tail-probe:";
    for prefix_len in [1usize, 3usize] {
        let (tmp, manager, request) = repository();
        let state = tmp.path().join("state");
        let codex_home = tmp.path().join("codex-home");
        let fake = tmp.path().join(format!("tail-release-{prefix_len}"));
        write_redactor_tail_wrapper(&fake, marker, prefix_len, true, 0, None);
        let log = Arc::new(Mutex::new(TurnDeltaLog::default()));
        let log_sink = log.clone();
        let runner = redactor_tail_runner(&manager, &state, &codex_home, fake, move |ev| {
            log_sink.lock().unwrap().record(ev);
        });
        let (admitted, _) = manager.accept(request).unwrap();
        let settled = finished(
            runner
                .schedule(&admitted.id, TurnMode::Start, "fixture".into())
                .unwrap(),
        )
        .await;
        let tokens = turn_tokens(&manager, &admitted.id);
        assert!(!tokens.is_empty(), "expected at least one turn");
        let (all_text, unfinished, turns) = {
            let log = log.lock().unwrap();
            (log.all_text(), log.current.clone(), log.turns.clone())
        };
        assert!(
            unfinished.is_empty(),
            "leftover unfinished deltas for prefix_len={prefix_len}: {unfinished:?}"
        );
        assert_eq!(
            turns.len(),
            tokens.len(),
            "expected one Finished event per turn for prefix_len={prefix_len} (status={:?}, detail={:?})",
            settled.status,
            settled.detail
        );
        for (idx, token) in tokens.iter().enumerate() {
            let expected_tail = &token[..prefix_len];
            let expected = format!("{marker}{expected_tail}");
            let (success, deltas) = &turns[idx];
            assert!(
                *success,
                "turn {idx} (prefix_len={prefix_len}) should finish cleanly"
            );
            assert_eq!(
                deltas.len(),
                2,
                "turn {idx} (prefix_len={prefix_len}) should emit safe prefix then EOF-flushed tail: {deltas:?}"
            );
            assert_eq!(
                deltas[0], marker,
                "turn {idx} (prefix_len={prefix_len}) first delta must exclude buffered prefix"
            );
            assert_eq!(
                deltas[1], expected_tail,
                "turn {idx} (prefix_len={prefix_len}) flushed tail must match token prefix"
            );
            assert_eq!(deltas.concat(), expected);
        }
        assert_no_token_leaks(&manager, &admitted.id, &all_text, settled.detail.as_deref());
        assert!(state.join("tmp").read_dir().unwrap().next().is_none());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn redactor_tail_stays_suppressed_without_native_success_frame() {
    let marker = "tail-probe:";
    for prefix_len in [1usize, 3usize] {
        let (tmp, manager, request) = repository();
        let state = tmp.path().join("state");
        let codex_home = tmp.path().join("codex-home");
        let fake = tmp
            .path()
            .join(format!("tail-missing-success-{prefix_len}"));
        write_redactor_tail_wrapper(&fake, marker, prefix_len, false, 0, None);
        let log = Arc::new(Mutex::new(TurnDeltaLog::default()));
        let log_sink = log.clone();
        let runner = redactor_tail_runner(&manager, &state, &codex_home, fake, move |ev| {
            log_sink.lock().unwrap().record(ev);
        });
        let (admitted, _) = manager.accept(request).unwrap();
        let settled = finished(
            runner
                .schedule(&admitted.id, TurnMode::Start, "fixture".into())
                .unwrap(),
        )
        .await;
        let tokens = turn_tokens(&manager, &admitted.id);
        assert!(!tokens.is_empty(), "expected at least one turn");
        let (all_text, deltas, turns) = {
            let log = log.lock().unwrap();
            (log.all_text(), log.current.clone(), log.turns.clone())
        };
        assert!(
            turns.is_empty(),
            "missing success frame must not emit Finished for prefix_len={prefix_len}: {turns:?}"
        );
        assert_eq!(
            deltas.len(),
            tokens.len(),
            "expected only safe prefix delta per turn for prefix_len={prefix_len}: {deltas:?} (status={:?}, detail={:?})",
            settled.status,
            settled.detail
        );
        assert!(
            deltas.iter().all(|d| d == marker),
            "undecided tail leaked without native success frame for prefix_len={prefix_len}: {deltas:?}"
        );
        assert_no_token_leaks(&manager, &admitted.id, &all_text, settled.detail.as_deref());
        assert!(state.join("tmp").read_dir().unwrap().next().is_none());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn redactor_tail_stays_suppressed_on_nonzero_exit() {
    let marker = "tail-probe:";
    let (tmp, manager, request) = repository();
    let state = tmp.path().join("state");
    let codex_home = tmp.path().join("codex-home");
    let fake = tmp.path().join("tail-nonzero-exit");
    write_redactor_tail_wrapper(&fake, marker, 3, true, 3, None);
    let log = Arc::new(Mutex::new(TurnDeltaLog::default()));
    let log_sink = log.clone();
    let runner = redactor_tail_runner(&manager, &state, &codex_home, fake, move |ev| {
        log_sink.lock().unwrap().record(ev);
    });
    let (admitted, _) = manager.accept(request).unwrap();
    let settled = finished(
        runner
            .schedule(&admitted.id, TurnMode::Start, "fixture".into())
            .unwrap(),
    )
    .await;
    let tokens = turn_tokens(&manager, &admitted.id);
    assert!(!tokens.is_empty(), "expected at least one turn");
    let (all_text, unfinished, turns) = {
        let log = log.lock().unwrap();
        (log.all_text(), log.current.clone(), log.turns.clone())
    };
    assert!(
        unfinished.is_empty(),
        "leftover unfinished deltas on non-zero exit: {unfinished:?}"
    );
    assert_eq!(
        turns.len(),
        tokens.len(),
        "expected one Finished event per turn (status={:?}, detail={:?})",
        settled.status,
        settled.detail
    );
    for (idx, (success, deltas)) in turns.iter().enumerate() {
        assert!(
            !*success,
            "non-zero exit turn {idx} must emit Finished {{ success: false }}"
        );
        assert_eq!(
            deltas,
            &[marker.to_owned()],
            "non-zero exit turn {idx} must not release buffered tail: {deltas:?}"
        );
    }
    assert_no_token_leaks(&manager, &admitted.id, &all_text, settled.detail.as_deref());
    assert!(state.join("tmp").read_dir().unwrap().next().is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn redactor_tail_stays_suppressed_on_cancelled_turn() {
    let marker = "cancel-probe:";
    let (tmp, manager, request) = repository();
    let state = tmp.path().join("state");
    let codex_home = tmp.path().join("codex-home");
    let barrier = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let address = barrier.local_addr().unwrap();
    let fake = tmp.path().join("tail-cancelled");
    write_redactor_tail_wrapper(&fake, marker, 3, true, 0, Some(address));
    let log = Arc::new(Mutex::new(TurnDeltaLog::default()));
    let log_sink = log.clone();
    let (saw_prefix_tx, saw_prefix_rx) = tokio::sync::oneshot::channel::<()>();
    let saw_prefix_tx = Arc::new(Mutex::new(Some(saw_prefix_tx)));
    let runner = redactor_tail_runner(&manager, &state, &codex_home, fake, move |ev| {
        if matches!(&ev, AgentEvent::TextDelta { text } if text == marker) {
            if let Some(tx) = saw_prefix_tx.lock().unwrap().take() {
                let _ = tx.send(());
            }
        }
        log_sink.lock().unwrap().record(ev);
    });
    let (admitted, _) = manager.accept(request).unwrap();
    let job = runner
        .schedule(&admitted.id, TurnMode::Start, "fixture".into())
        .unwrap();
    let (pending, _) = tokio::time::timeout(Duration::from_secs(10), barrier.accept())
        .await
        .unwrap()
        .unwrap();
    let mut signal = [0; 6];
    let mut filled = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        while filled < signal.len() {
            pending.readable().await.unwrap();
            match pending.try_read(&mut signal[filled..]) {
                Ok(0) => panic!("barrier closed before ready signal"),
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(e) => panic!("barrier read error: {e}"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(&signal, b"ready\n");
    tokio::time::timeout(Duration::from_secs(10), saw_prefix_rx)
        .await
        .unwrap()
        .unwrap();
    runner.cancel(&admitted.id).unwrap();
    let settled = finished(job).await;
    drop(pending);
    let expected = if polyclave_os::hard_stop_excludes_writers() {
        RunStatus::Interrupted
    } else {
        RunStatus::NeedsReview
    };
    assert_eq!(settled.status, expected);
    let tokens = turn_tokens(&manager, &admitted.id);
    assert_eq!(tokens.len(), 1, "cancelled turn must not retry");
    let (all_text, unfinished, turns) = {
        let log = log.lock().unwrap();
        (log.all_text(), log.current.clone(), log.turns.clone())
    };
    assert!(
        turns.iter().all(|(success, _)| !*success),
        "cancelled turn must not emit Finished {{ success: true }}: {turns:?}"
    );
    let emitted_deltas: Vec<String> = turns
        .into_iter()
        .flat_map(|(_, deltas)| deltas)
        .chain(unfinished)
        .collect();
    assert_eq!(
        emitted_deltas,
        vec![marker.to_owned()],
        "cancelled turn must not release buffered tail: {emitted_deltas:?}"
    );
    assert_no_token_leaks(&manager, &admitted.id, &all_text, settled.detail.as_deref());
    assert!(state.join("tmp").read_dir().unwrap().next().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn burst_at_worker_exit_drains_stdout_and_releases_turn() {
    let (tmp, manager, request) = repository();
    let host = "worker-burst".to_owned();
    let (addr, server) = Mcp::new(
        manager.store.clone(),
        host.clone(),
        Arc::new(manager.clone()),
    )
    .listen()
    .await
    .unwrap();
    let (run, _) = manager.accept(request).unwrap();
    let fake = std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent"));
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let event_count = count.clone();
    let store = manager.store.clone();
    let runner = TurnRunner::new(
        manager.clone(),
        &tmp.path().join("state"),
        host,
        RunnerConfig {
            supervisor: fake.clone(),
            mcp_url: format!("http://{addr}/mcp"),
            codex: fake,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        move |run_id, event| match event {
            AgentEvent::Session { .. } => {
                let identity = store
                    .read(|db| {
                        Ok(db.query_row(
                            "SELECT os_proc_id,proc_started_at FROM turns WHERE run_id=?1",
                            [run_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get(1)?)),
                        )?)
                    })
                    .unwrap();
                let supervisor = polyclave_os::ProcessIdentity {
                    pid: identity.0.parse().unwrap(),
                    started_at: identity.1,
                };
                // Hold the consumer while the producer fills the queue. The
                // supervisor's exit releases this barrier.
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                while polyclave_os::process_identity(supervisor.pid)
                    .unwrap()
                    .as_ref()
                    == Some(&supervisor)
                {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "supervisor did not exit"
                    );
                    std::thread::yield_now();
                }
                #[cfg(unix)]
                loop {
                    // Darwin's identity lookup can stop reporting an exiting
                    // child before waitpid reports the zombie.
                    let status = std::process::Command::new("ps")
                        .args(["-p", &supervisor.pid.to_string(), "-o", "stat="])
                        .output()
                        .unwrap();
                    let state = String::from_utf8(status.stdout).unwrap();
                    if state.trim().starts_with('Z') || !status.status.success() {
                        break;
                    }
                    assert!(
                        std::time::Instant::now() < deadline,
                        "supervisor was not waitable"
                    );
                }
            }
            AgentEvent::TextDelta { text } if text == "burst" => {
                event_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            _ => {}
        },
    )
    .unwrap();
    let job = runner
        .schedule(
            &run.id,
            TurnMode::Start,
            "Fixture: stdout burst before exit".into(),
        )
        .unwrap();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || done_tx.send(job.join()).ok());
    let done = done_rx.recv_timeout(Duration::from_secs(15));
    server.abort();
    assert_eq!(
        done.expect("worker did not settle")
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Done
    );
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 280);
    let revoked = manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT mcp_revoked FROM turns WHERE run_id=?1",
                [&run.id],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap();
    assert!(revoked);
    assert!(matches!(runner.cancel(&run.id), Err(Error::ConflictError)));
}
#[tokio::test]
async fn commit_and_stage_uses_only_the_authorized_attempt_and_preserves_r1() {
    use serde_json::{json, Value};

    let (tmp, manager, mut request) = repository();
    let source = manager
        .store
        .hub_enqueue("hub", "stage-test", "Modify allowed.txt")
        .unwrap();
    let ticket = manager
        .store
        .hub_ticket(
            "hub",
            source.id,
            "Stage test",
            json!({
                "goal": "Modify allowed.txt",
                "allowed_paths": ["allowed.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            2,
        )
        .unwrap();
    request.ticket_id = Some(ticket.id);
    let (run, _) = manager.accept(request).unwrap();
    let work = manager.begin(&run.id, TurnMode::Start).unwrap();
    let (host, key) = ("stage-host", "stage-fixture-token");
    let rid = run.id.clone();
    let worker = run.worker_session_id.clone();
    let attempt = work.attempt.id;
    manager.store.write(move |db| {
        db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt])?;
        db.execute(
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
             VALUES(1,?1,?2,?3,'start','running','authorized',?4,'boot',?5,'now')",
            rusqlite::params![worker, rid, attempt, host, key],
        )?;
        Ok(())
    }).unwrap();
    let (addr, server) = Mcp::new(manager.store.clone(), host, Arc::new(manager.clone()))
        .listen()
        .await
        .unwrap();
    let call = |token: &'static str, name: &'static str, args: Value| {
        tokio::task::spawn_blocking(move || staging_rpc(addr, token, name, args))
    };
    std::fs::write(work.workspace.cwd.join("allowed.txt"), "approved").unwrap();
    std::fs::write(work.workspace.cwd.join("outside.txt"), "outside mandate").unwrap();

    let denied = call(
        key,
        "commit_and_stage",
        json!({"message":"scope test","paths":["outside.txt"]}),
    )
    .await
    .unwrap();
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    let unfiltered = call(key, "commit_and_stage", json!({"message":"all changes"}))
        .await
        .unwrap();
    assert_eq!(unfiltered["result"]["isError"], true, "{unfiltered}");
    let wrong_turn = call(
        "stale-fixture-token",
        "commit_and_stage",
        json!({"message":"stale"}),
    )
    .await
    .unwrap();
    assert_eq!(wrong_turn["http_status"], 401);
    let target = work.id.full_ref();
    assert!(git(
        &work.workspace.staging,
        &["for-each-ref", "--format=%(objectname)", &target]
    )
    .is_empty());

    let git_binary = polyclave_os::resolve_cli_binary(std::path::Path::new("git")).unwrap();
    let state = polyclave_os::canonical_real_path(&tmp.path().join("state")).unwrap();
    std::fs::create_dir_all(state.join("tmp")).unwrap();
    let url = format!("http://{addr}/mcp");
    let ctx = polyclave_adapters::WorkerContext {
        executable: &git_binary,
        state_dir: &state,
        worktree: &work.workspace.cwd,
        staging: &work.workspace.staging,
        primary_repo: &work.id.run.repo,
        final_mirror: &work.id.run.mirror,
        mcp_url: &url,
        turn_id: 1,
        token: key,
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    let codex = polyclave_adapters::codex_worker(&ctx).unwrap();
    let sandbox_roots = codex
        .args
        .iter()
        .find_map(|arg| {
            arg.to_str()?
                .strip_prefix("sandbox_workspace_write.writable_roots=")
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(sandbox_roots).unwrap(),
        json!([
            work.workspace.cwd,
            work.workspace.staging.join("polyclave-tmp")
        ])
    );
    assert!(
        !serde_json::from_str::<Vec<std::path::PathBuf>>(sandbox_roots)
            .unwrap()
            .contains(&work.workspace.staging)
    );
    assert!(codex
        .args
        .iter()
        .any(|arg| arg == "sandbox_workspace_write.exclude_tmpdir_env_var=true"));
    assert!(codex
        .args
        .iter()
        .any(|arg| arg == "sandbox_workspace_write.exclude_slash_tmp=true"));

    #[cfg(target_os = "macos")]
    {
        polyclave_adapters::set_claude_keychain_disabled(true);
        let isolation = polyclave_adapters::default_worker_isolation(&state).unwrap();
        let cmd =
            polyclave_adapters::claude_worker(&ctx, uuid::Uuid::new_v4(), Some(isolation.as_ref()))
                .unwrap();
        for path in [
            work.workspace.cwd.join(".git/fixture"),
            work.workspace.staging.join("fixture"),
        ] {
            let output = std::process::Command::new(&cmd.executable)
                .args(&cmd.args[..2])
                .args(["/bin/sh", "-c", "printf denied > \"$1\"", "fixture"])
                .arg(&path)
                .env_clear()
                .envs(cmd.env.iter().cloned())
                .output()
                .unwrap();
            assert!(!output.status.success(), "worker could write Git metadata");
            assert!(!path.exists());
        }
    }

    let staged = call(
        key,
        "commit_and_stage",
        json!({"message":"Commit allowed file","paths":["allowed.txt"]}),
    )
    .await
    .unwrap();
    assert_eq!(staged["result"]["isError"], false, "{staged}");
    let sha = staged["result"]["structuredContent"]["sha"]
        .as_str()
        .unwrap();
    let replay = call(
        key,
        "commit_and_stage",
        json!({"message":"retry","paths":["allowed.txt"]}),
    )
    .await
    .unwrap();
    assert_eq!(replay["result"]["structuredContent"]["sha"], sha);
    assert_eq!(git(&work.workspace.staging, &["rev-parse", &target]), sha);
    assert_eq!(
        git(
            &work.workspace.staging,
            &[
                "log",
                "-1",
                "--format=%(trailers:key=Run-Id,valueonly)",
                sha
            ]
        ),
        run.id
    );
    assert_eq!(
        git(
            &work.workspace.staging,
            &["diff", "--name-only", &run.base_sha, sha]
        ),
        "allowed.txt"
    );
    assert_eq!(
        git(&work.workspace.cwd, &["rev-parse", "HEAD"]),
        run.base_sha
    );
    assert_eq!(git(&work.id.run.repo, &["rev-parse", "HEAD"]), run.base_sha);
    assert!(!work.id.run.repo.join("allowed.txt").exists());
    assert!(git(
        &work.id.run.mirror,
        &["for-each-ref", "--format=%(objectname)", &target]
    )
    .is_empty());
    assert!(manager.get(&run.id).unwrap().result_sha.is_none());

    let receipt = call(
        key,
        "submit_result",
        json!({"run_id":run.id,"branch":work.attempt.branch,"sha":sha}),
    )
    .await
    .unwrap();
    assert_eq!(receipt["result"]["isError"], false, "{receipt}");
    assert_eq!(git(&work.id.run.mirror, &["rev-parse", &target]), sha);
    let late = call(
        key,
        "commit_and_stage",
        json!({"message":"after receipt","paths":["allowed.txt"]}),
    )
    .await
    .unwrap();
    assert_eq!(late["result"]["isError"], true, "{late}");
    server.abort();
}

/// Connects to a local test listener with a bounded retry on transient loopback
/// errors (`TimedOut` / Windows `WSAETIMEDOUT` 10060, `ConnectionRefused`,
/// `ConnectionReset`, `Interrupted`) under parallel test load.
fn connect_loopback(addr: std::net::SocketAddr) -> std::net::TcpStream {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return std::net::TcpStream::connect(addr).unwrap();
        }
        let timeout = remaining.min(Duration::from_secs(2));
        match std::net::TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return stream,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::ConnectionRefused
                        | std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::Interrupted
                ) && std::time::Instant::now() < deadline =>
            {
                std::thread::yield_now();
            }
            Err(err) => panic!("loopback connect to {addr} failed: {err}"),
        }
    }
}

fn staging_rpc(
    addr: std::net::SocketAddr,
    token: &str,
    name: &str,
    args: serde_json::Value,
) -> serde_json::Value {
    use std::io::Write;
    let mut stream = connect_loopback(addr);
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string();
    write!(stream, "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    if headers.starts_with("HTTP/1.1 401") {
        return serde_json::json!({"http_status": 401});
    }
    assert!(headers.starts_with("HTTP/1.1 200"), "{headers}");
    serde_json::from_str(body).unwrap()
}

#[tokio::test]
async fn revision_commit_and_stage_preserves_prior_attempt_changes_with_partial_paths() {
    use serde_json::{json, Value};

    let (_tmp, manager, mut request) = repository();
    let source = manager
        .store
        .hub_enqueue("hub", "rev-stage-test", "Modify a.rs and b.rs")
        .unwrap();
    let ticket = manager
        .store
        .hub_ticket(
            "hub",
            source.id,
            "Revision stage test",
            json!({
                "goal": "Modify a.rs and b.rs",
                "allowed_paths": ["a.rs", "b.rs"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            2,
        )
        .unwrap();
    request.ticket_id = Some(ticket.id);
    let (run, _) = manager.accept(request).unwrap();
    let work1 = manager.begin(&run.id, TurnMode::Start).unwrap();
    let (host, key1, key2) = ("rev-stage-host", "rev-key-1", "rev-key-2");
    let rid = run.id.clone();
    let worker = run.worker_session_id.clone();
    let attempt1 = work1.attempt.id;
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt1])?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES(1,?1,?2,?3,'start','running','authorized',?4,'boot',?5,'now')",
                rusqlite::params![worker, rid, attempt1, host, key1],
            )?;
            Ok(())
        })
        .unwrap();

    let (addr, server) = Mcp::new(manager.store.clone(), host, Arc::new(manager.clone()))
        .listen()
        .await
        .unwrap();
    let call = |token: &'static str, name: &'static str, args: Value| {
        tokio::task::spawn_blocking(move || staging_rpc(addr, token, name, args))
    };

    std::fs::write(work1.workspace.cwd.join("a.rs"), "v1 a\n").unwrap();
    std::fs::write(work1.workspace.cwd.join("b.rs"), "v1 b\n").unwrap();
    let staged1 = call(
        key1,
        "commit_and_stage",
        json!({"message": "attempt 1", "paths": ["a.rs", "b.rs"]}),
    )
    .await
    .unwrap();
    assert_eq!(staged1["result"]["isError"], false, "{staged1}");
    let sha1 = staged1["result"]["structuredContent"]["sha"]
        .as_str()
        .unwrap()
        .to_owned();

    let receipt1 = call(
        key1,
        "submit_result",
        json!({"run_id": run.id, "branch": work1.attempt.branch, "sha": sha1}),
    )
    .await
    .unwrap();
    assert_eq!(receipt1["result"]["isError"], false, "{receipt1}");

    let rid = run.id.clone();
    let sha1_db = sha1.clone();
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE turns SET status='completed', mcp_revoked=1 WHERE id=1", [])?;
            db.execute("UPDATE attempts SET status='completed' WHERE id=?1", [attempt1])?;
            db.execute(
                "UPDATE runs SET status='done', result_sha=?2, result_source='agent', accepted_attempt_id=?3, detail=NULL WHERE id=?1",
                rusqlite::params![rid, sha1_db, attempt1],
            )?;
            Ok(())
        })
        .unwrap();

    let work2 = manager.begin_revision(&run.id).unwrap();
    assert_eq!(work2.attempt.attempt_no, 2);
    assert_eq!(
        manager
            .store
            .attempt_from_sha(work2.attempt.id)
            .unwrap()
            .as_deref(),
        Some(sha1.as_str())
    );

    let rid = run.id.clone();
    let worker = run.worker_session_id.clone();
    let attempt2 = work2.attempt.id;
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt2])?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES(2,?1,?2,?3,'worker_chat','running','authorized',?4,'boot',?5,'now')",
                rusqlite::params![worker, rid, attempt2, host, key2],
            )?;
            Ok(())
        })
        .unwrap();

    // Modify ONLY a.rs in Attempt 2 and pass only paths: ["a.rs"]
    std::fs::write(work2.workspace.cwd.join("a.rs"), "v2 a\n").unwrap();
    let staged2 = call(
        key2,
        "commit_and_stage",
        json!({"message": "attempt 2 partial", "paths": ["a.rs"]}),
    )
    .await
    .unwrap();
    assert_eq!(staged2["result"]["isError"], false, "{staged2}");
    let sha2 = staged2["result"]["structuredContent"]["sha"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(
        git(
            &work2.workspace.staging,
            &["rev-parse", &format!("{sha2}^")]
        ),
        sha1
    );
    assert_eq!(
        git(&work2.workspace.staging, &["show", &format!("{sha2}:a.rs")]),
        "v2 a"
    );
    assert_eq!(
        git(&work2.workspace.staging, &["show", &format!("{sha2}:b.rs")]),
        "v1 b"
    );

    let receipt2 = call(
        key2,
        "submit_result",
        json!({"run_id": run.id, "branch": work2.attempt.branch, "sha": sha2}),
    )
    .await
    .unwrap();
    assert_eq!(receipt2["result"]["isError"], false, "{receipt2}");
    let target2 = work2.id.full_ref();
    assert_eq!(git(&work2.id.run.mirror, &["rev-parse", &target2]), sha2);
    server.abort();
}

#[tokio::test]
async fn prelaunch_error_persists_into_run_detail_and_default_max_attempts_is_five() {
    polyclave_adapters::set_claude_keychain_disabled(true);
    let f = fixture().await;
    let mut req = f.request.clone();
    req.vendor = polyclave_proto::Vendor::Claude;
    let (admitted, _) = f.manager.accept(req).unwrap();
    assert_eq!(admitted.max_attempts, 5);
    let job = f
        .runner
        .schedule(
            &admitted.id,
            TurnMode::Start,
            "claude without isolation".into(),
        )
        .unwrap();
    let settled = finished(job).await;
    assert_eq!(settled.status, RunStatus::Interrupted);
    assert_eq!(
        settled.detail.as_deref(),
        Some("Claude worker not started: no verified external filesystem and network sandbox is available")
    );
}

#[tokio::test]
async fn revision_commit_and_stage_resolves_earlier_attempt_when_previous_attempt_has_no_commit() {
    use serde_json::{json, Value};

    let (_tmp, manager, mut request) = repository();
    let source = manager
        .store
        .hub_enqueue("hub", "rev-skip-test", "Modify a.rs and b.rs")
        .unwrap();
    let ticket = manager
        .store
        .hub_ticket(
            "hub",
            source.id,
            "Revision skip test",
            json!({
                "goal": "Modify a.rs and b.rs",
                "allowed_paths": ["a.rs", "b.rs"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            2,
        )
        .unwrap();
    request.ticket_id = Some(ticket.id);
    let (run, _) = manager.accept(request).unwrap();
    let work1 = manager.begin(&run.id, TurnMode::Start).unwrap();
    let (host, key1, key3) = ("rev-skip-host", "rev-skip-1", "rev-skip-3");
    let rid = run.id.clone();
    let worker = run.worker_session_id.clone();
    let attempt1 = work1.attempt.id;
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt1])?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES(1,?1,?2,?3,'start','running','authorized',?4,'boot',?5,'now')",
                rusqlite::params![worker, rid, attempt1, host, key1],
            )?;
            Ok(())
        })
        .unwrap();

    let (addr, server) = Mcp::new(manager.store.clone(), host, Arc::new(manager.clone()))
        .listen()
        .await
        .unwrap();
    let call = |token: &'static str, name: &'static str, args: Value| {
        tokio::task::spawn_blocking(move || staging_rpc(addr, token, name, args))
    };

    std::fs::write(work1.workspace.cwd.join("a.rs"), "v1 a\n").unwrap();
    std::fs::write(work1.workspace.cwd.join("b.rs"), "v1 b\n").unwrap();
    let staged1 = call(
        key1,
        "commit_and_stage",
        json!({"message": "attempt 1", "paths": ["a.rs", "b.rs"]}),
    )
    .await
    .unwrap();
    assert_eq!(staged1["result"]["isError"], false, "{staged1}");
    let sha1 = staged1["result"]["structuredContent"]["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    let receipt1 = call(
        key1,
        "submit_result",
        json!({"run_id": run.id, "branch": work1.attempt.branch, "sha": sha1}),
    )
    .await
    .unwrap();
    assert_eq!(receipt1["result"]["isError"], false, "{receipt1}");

    let rid = run.id.clone();
    let sha1_db = sha1.clone();
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE turns SET status='completed', mcp_revoked=1 WHERE id=1", [])?;
            db.execute("UPDATE attempts SET status='completed' WHERE id=?1", [attempt1])?;
            db.execute(
                "UPDATE runs SET status='done', result_sha=?2, result_source='agent', accepted_attempt_id=?3, detail=NULL WHERE id=?1",
                rusqlite::params![rid, sha1_db, attempt1],
            )?;
            Ok(())
        })
        .unwrap();

    // Attempt 2 starts a revision from sha1, but is superseded without committing.
    let work2 = manager.begin_revision(&run.id).unwrap();
    assert_eq!(work2.attempt.attempt_no, 2);
    let rid = run.id.clone();
    let sha1_db = sha1.clone();
    let attempt2 = work2.attempt.id;
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE attempts SET status='superseded' WHERE id=?1", [attempt2])?;
            db.execute(
                "UPDATE runs SET status='done', result_sha=?2, result_source='agent', accepted_attempt_id=?3, detail=NULL WHERE id=?1",
                rusqlite::params![rid, sha1_db, attempt1],
            )?;
            Ok(())
        })
        .unwrap();

    // Attempt 3 also revises from Attempt 1's sha1; Attempt 2 has no ref in the mirror.
    let work3 = manager.begin_revision(&run.id).unwrap();
    assert_eq!(work3.attempt.attempt_no, 3);
    let rid = run.id.clone();
    let worker = run.worker_session_id.clone();
    let attempt3 = work3.attempt.id;
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt3])?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES(3,?1,?2,?3,'worker_chat','running','authorized',?4,'boot',?5,'now')",
                rusqlite::params![worker, rid, attempt3, host, key3],
            )?;
            Ok(())
        })
        .unwrap();

    std::fs::write(work3.workspace.cwd.join("a.rs"), "v3 a\n").unwrap();
    let staged3 = call(
        key3,
        "commit_and_stage",
        json!({"message": "attempt 3 partial", "paths": ["a.rs"]}),
    )
    .await
    .unwrap();
    assert_eq!(staged3["result"]["isError"], false, "{staged3}");
    let sha3 = staged3["result"]["structuredContent"]["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        git(
            &work3.workspace.staging,
            &["rev-parse", &format!("{sha3}^")]
        ),
        sha1
    );
    assert_eq!(
        git(&work3.workspace.staging, &["show", &format!("{sha3}:b.rs")]),
        "v1 b"
    );
    server.abort();
}

#[test]
fn run_reasoning_effort_persists_across_reopen_and_revision_reuses_worker_session() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    std::fs::write(repo.join("a.rs"), "v0\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "init"]);

    let db_path = dir.path().join("ledger.db");
    let state_dir = dir.path().join("state");
    let store = polyclave_store::Store::open(&db_path).unwrap();
    let repo_canon = polyclave_os::canonical_real_path(&repo).unwrap();
    let repo_text = repo_canon.to_str().unwrap().to_owned();
    store
        .write({
            let repo_text = repo_text.clone();
            move |db| {
                db.execute(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('builtin-hub','Hub','codex_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('s1','Hub','hub',?1,'builtin-hub','default','now')",
                    [&repo_text],
                )?;
                Ok(())
            }
        })
        .unwrap();

    std::fs::create_dir_all(&state_dir).unwrap();
    let mirror = Arc::new(polyclave_core::mirror::MirrorManager::new(&state_dir).unwrap());
    let manager = RunManager::new(store, mirror);
    let mut req = RunRequest {
        hub_session_id: "s1".into(),
        request_id: "req-effort-persist".into(),
        vendor: polyclave_proto::Vendor::Codex,
        model: Some("gpt-6.1-terra".into()),
        reasoning_effort: Some(polyclave_proto::ReasoningEffort::Xhigh),
        repo_cwd: repo.clone(),
        instructions: "do work".into(),
        base_branch: "main".into(),
        ticket_id: None,
        review_only: false,
    };
    let (run, created) = manager.accept(req.clone()).unwrap();
    assert!(created);
    drop(manager);

    let reopened_store = polyclave_store::Store::open(&db_path).unwrap();
    let reopened_mirror = Arc::new(polyclave_core::mirror::MirrorManager::new(&state_dir).unwrap());
    let reopened = RunManager::new(reopened_store, reopened_mirror);

    let (replayed, created_again) = reopened.accept(req.clone()).unwrap();
    assert!(!created_again);
    assert_eq!(replayed.id, run.id);

    req.reasoning_effort = Some(polyclave_proto::ReasoningEffort::Low);
    assert!(matches!(
        reopened.accept(req),
        Err(polyclave_store::Error::ConflictError)
    ));

    let work1 = reopened.begin(&run.id, TurnMode::Start).unwrap();
    assert_eq!(
        work1.reasoning_effort,
        Some(polyclave_proto::ReasoningEffort::Xhigh)
    );

    let head_sha = git(&repo, &["rev-parse", "HEAD"]);
    git(
        &work1.id.run.mirror,
        &["update-ref", &work1.id.full_ref(), &head_sha],
    );
    let attempt1 = work1.attempt.id;
    let rid = run.id.clone();
    let payload = serde_json::json!({"sha": head_sha}).to_string();
    reopened
        .store
        .write(move |db| {
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES(1,'s1',?1,?2,'start','completed','authorized','host','boot','tok','now')",
                rusqlite::params![rid, attempt1],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,?2,1,1,?3,'now')",
                rusqlite::params![rid, attempt1, payload],
            )?;
            db.execute(
                "UPDATE attempts SET status='completed', agent_thread_id='thread-abc-123' WHERE id=?1",
                [attempt1],
            )?;
            db.execute(
                "UPDATE runs SET status='done', result_sha=?2, result_source='agent', accepted_attempt_id=?3 WHERE id=?1",
                rusqlite::params![rid, head_sha, attempt1],
            )?;
            Ok(())
        })
        .unwrap();

    let work2 = reopened.begin_revision(&run.id).unwrap();
    assert_eq!(work2.attempt.attempt_no, 2);
    assert_eq!(
        work2.reasoning_effort,
        Some(polyclave_proto::ReasoningEffort::Xhigh)
    );
    assert_eq!(
        work2.attempt.agent_thread_id.as_deref(),
        Some("thread-abc-123")
    );
}

#[tokio::test]
async fn an_agy_worker_gets_commit_and_stage_but_dsh_does_not() {
    use serde_json::json;
    use std::io::Write;

    for (vendor, expected) in [
        (polyclave_proto::Vendor::Agy, true),
        (polyclave_proto::Vendor::Dsh, true),
    ] {
        let (_tmp, manager, mut request) = repository();
        request.vendor = vendor;
        let (run, _) = manager.accept(request).unwrap();
        let work = manager.begin(&run.id, TurnMode::Start).unwrap();
        let (host, key) = ("list-host", "list-fixture-token");
        let rid = run.id.clone();
        let worker = run.worker_session_id.clone();
        let attempt = work.attempt.id;
        manager.store.write(move |db| {
            db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt])?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES(1,?1,?2,?3,'start','running','authorized',?4,'boot',?5,'now')",
                rusqlite::params![worker, rid, attempt, host, key],
            )?;
            Ok(())
        }).unwrap();
        let (addr, server) = Mcp::new(manager.store.clone(), host, Arc::new(manager.clone()))
            .listen()
            .await
            .unwrap();
        let names = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}).to_string();
            write!(stream, "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            let (_, body) = response.split_once("\r\n\r\n").unwrap();
            let value: serde_json::Value = serde_json::from_str(body).unwrap();
            value["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        })
        .await
        .unwrap();
        assert_eq!(
            names.iter().any(|n| n == "commit_and_stage"),
            expected,
            "{vendor:?}: {names:?}"
        );
        assert!(names.iter().any(|n| n == "submit_result"));
        server.abort();
    }
}

#[tokio::test]
async fn all_four_vendors_host_staging_and_mcp_can_stage_matrix() {
    use serde_json::json;
    use std::io::Write;

    for vendor in polyclave_adapters::ALL_VENDORS {
        assert!(
            polyclave_core::runs::uses_host_staging(vendor),
            "expected uses_host_staging=true for {vendor:?}"
        );
        let (_tmp, manager, mut request) = repository();
        request.vendor = vendor;
        let (run, _) = manager.accept(request).unwrap();
        let work = manager.begin(&run.id, TurnMode::Start).unwrap();
        let (host, key) = ("matrix-host", "matrix-fixture-token");
        let rid = run.id.clone();
        let worker = run.worker_session_id.clone();
        let attempt = work.attempt.id;
        manager
            .store
            .write(move |db| {
                db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt])?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(1,?1,?2,?3,'start','running','authorized',?4,'boot',?5,'now')",
                    rusqlite::params![worker, rid, attempt, host, key],
                )?;
                Ok(())
            })
            .unwrap();
        let (addr, server) = Mcp::new(manager.store.clone(), host, Arc::new(manager.clone()))
            .listen()
            .await
            .unwrap();
        let names = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let body =
                json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}).to_string();
            write!(
                stream,
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            let (_, body) = response.split_once("\r\n\r\n").unwrap();
            let value: serde_json::Value = serde_json::from_str(body).unwrap();
            value["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        })
        .await
        .unwrap();
        assert!(
            names.iter().any(|n| n == "commit_and_stage"),
            "{vendor:?}: {names:?}"
        );
        assert!(
            names.iter().any(|n| n == "submit_result"),
            "{vendor:?}: {names:?}"
        );
        server.abort();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn dsh_worker_end_to_end_stages_and_submits_with_strict_fake() {
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    let mut f = fixture().await;
    let empty_user_dsh = f._temp.path().join("empty-user-dsh");
    std::fs::create_dir_all(&empty_user_dsh).unwrap();
    let fake_dsh = f._temp.path().join("strict-e2e-dsh");
    let script = r#"#!/usr/bin/env python3
import json, os, re, stat, sys, urllib.request

argv = sys.argv[1:]
assert argv[:3] == ["--profile", "headless", "--patch"], argv
idx = 2
patch_path = None
while idx < len(argv) and argv[idx] == "--patch":
    patch_path = argv[idx + 1]
    idx += 2
assert patch_path is not None, argv
assert "--model" not in argv, argv
rest = argv[idx:]
assert rest[:5] == ["--json", "--permission-mode", "workspace-write", "--approval-policy", "never"], rest
assert rest[-1] == "-", rest
assert "--add-dir" in rest, rest

assert os.environ.get("DSH_PERMISSION_MODE") == "workspace-write", os.environ
assert "POLYCLAVE_MCP_TOKEN" not in os.environ, os.environ
assert os.environ.get("DSH_HOME", "").endswith("isolated-homes/dsh"), os.environ
assert stat.S_IMODE(os.stat(patch_path).st_mode) == 0o600

patch_text = open(patch_path, "r", encoding="utf-8").read()
assert "- id: credentials\n  disabled: false\n" in patch_text, patch_text
assert "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: \"deepseek-reasoner\"" in patch_text, patch_text
assert "    reasoningEffort: max\n" in patch_text, patch_text
assert "- insert:\n    - id: mcp-polyclave\n      name: '@deepseek-ai/dsh-mcp-client'" in patch_text, patch_text

url = json.loads(re.search(r'^\s+url:\s+(".*")$', patch_text, re.M).group(1))
auth = json.loads(re.search(r'^\s+Authorization:\s+(".*")$', patch_text, re.M).group(1))
assert auth.startswith("Bearer "), auth
token = auth[len("Bearer "):]
assert token not in " ".join(argv), argv

prompt = sys.stdin.read()
run_id = next(l[len("Run: "):] for l in prompt.splitlines() if l.startswith("Run: "))
branch = next(l[len("Attempt branch: "):] for l in prompt.splitlines() if l.startswith("Attempt branch: "))
assert "commit_and_stage" in prompt, prompt

def rpc(name, arguments):
    req = urllib.request.Request(
        url,
        data=json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": arguments}}).encode(),
        headers={"Authorization": auth, "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req) as resp:
        assert resp.status == 200
        return json.loads(resp.read().decode())

print(json.dumps({"type": "session", "sessionId": "dsh-e2e-thread"}), flush=True)
print(json.dumps({"type": "status", "status": "turn_start"}), flush=True)
print(json.dumps({"type": "thinking", "text": "planning dsh edit"}), flush=True)
print(json.dumps({"type": "text", "text": "leaked " + token}), flush=True)

with open("allowed.txt", "w", encoding="utf-8") as fh:
    fh.write("dsh staged change\n")

staged = rpc("commit_and_stage", {"message": "dsh host stage", "paths": ["allowed.txt"]})
assert staged["result"]["isError"] is False, staged
sha = staged["result"]["structuredContent"]["sha"]

receipt = rpc("submit_result", {"run_id": run_id, "branch": branch, "sha": sha, "tests": "cargo test dsh", "tests_status": "passed"})
assert receipt["result"]["isError"] is False, receipt

print(json.dumps({"type": "text", "text": "staged ok"}), flush=True)
print(json.dumps({"type": "final", "sessionId": "dsh-e2e-thread", "reason": {"kind": "completed"}, "text": "staged ok"}), flush=True)
"#;
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();
    f.runner = f
        .runner
        .clone()
        .with_dsh(fake_dsh)
        .with_dsh_user_home(empty_user_dsh)
        .with_isolation(Some(Arc::new(PassThroughIsolation)));

    let msg = f
        .manager
        .store
        .hub_enqueue("hub", "m-dsh", "stage allowed.txt")
        .unwrap();
    let ticket = f
        .manager
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "DSH staging scope",
            json!({
                "goal": "edit allowed.txt",
                "allowed_paths": ["allowed.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            2,
        )
        .unwrap();

    let mut req = f.request.clone();
    req.request_id = "dsh-e2e-r1".into();
    req.vendor = polyclave_proto::Vendor::Dsh;
    req.model = Some("deepseek-reasoner".into());
    req.reasoning_effort = Some(polyclave_proto::ReasoningEffort::Max);
    req.instructions = "edit allowed.txt".into();
    req.ticket_id = Some(ticket.id);
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = f
        .runner
        .schedule(&admitted.id, TurnMode::Start, "edit allowed.txt".into())
        .unwrap();
    let result = finished(job).await;
    assert_eq!(result.status, RunStatus::Done, "{result:?}");

    let mirror: String = f
        .manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT mirror_remote FROM runs WHERE id=?1",
                [&result.id],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    let tip = git(
        std::path::Path::new(&mirror),
        &["rev-parse", &format!("refs/heads/agent/{}/a1", result.id)],
    );
    assert_eq!(result.result_sha.as_deref(), Some(tip.as_str()));
    assert_eq!(
        git(
            std::path::Path::new(&mirror),
            &["show", &format!("{tip}:allowed.txt")]
        ),
        "dsh staged change"
    );
    let events = f.events.lock().unwrap();
    assert!(events.contains(&AgentEvent::Session {
        id: "dsh-e2e-thread".into()
    }));
    assert!(events.contains(&AgentEvent::ReasoningDelta {
        text: "planning dsh edit".into()
    }));
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "staged ok".into()
    }));
    assert!(!events.iter().any(|ev| match ev {
        AgentEvent::TextDelta { text } | AgentEvent::ReasoningDelta { text } => {
            text.contains("leaked ")
        }
        _ => false,
    }));
    drop(events);
    assert!(f
        ._temp
        .path()
        .join("state/tmp")
        .read_dir()
        .unwrap()
        .next()
        .is_none());
    assert!(f._temp.path().join("state/isolated-homes/dsh").is_dir());
}

#[cfg(unix)]
#[tokio::test]
async fn dsh_review_only_runner_passes_max_to_its_reviewer_overlay() {
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    let mut f = fixture().await;
    let fake_dsh = f._temp.path().join("review-only-dsh");
    let script = r#"#!/usr/bin/env python3
import json, os, re, sys, urllib.request

argv = sys.argv[1:]
assert argv[:3] == ["--profile", "headless", "--patch"], argv
idx = 2
patch_path = None
while idx < len(argv) and argv[idx] == "--patch":
    patch_path = argv[idx + 1]
    idx += 2
assert patch_path is not None, argv
rest = argv[idx:]
assert rest[:5] == ["--json", "--permission-mode", "danger-full-access", "--approval-policy", "never"], rest
assert "--add-dir" not in rest, rest
assert rest[-1] == "-", rest
assert os.environ.get("DSH_PERMISSION_MODE") == "danger-full-access", os.environ

patch_text = open(patch_path, "r", encoding="utf-8").read()
assert "    provider: deepseek-official\n" in patch_text, patch_text
assert "    model: \"deepseek-flash\"\n" in patch_text, patch_text
assert "    reasoningEffort: max\n" in patch_text, patch_text
assert "- id: tool-fs\n  config:\n    read: true\n    readImage: true\n    write: false\n    edit: false\n    applyPatch: false\n" in patch_text, patch_text

url = json.loads(re.search(r'^\s+url:\s+(".*")$', patch_text, re.M).group(1))
auth = json.loads(re.search(r'^\s+Authorization:\s+(".*")$', patch_text, re.M).group(1))
prompt = sys.stdin.read()
assert "This is a review-only Run" in prompt, prompt
assert "do not modify or commit files" in prompt.splitlines()[2], prompt
assert "existing checks" in prompt.splitlines()[2], prompt
assert "$CARGO_TARGET_DIR" in prompt.splitlines()[2], prompt
assert "submit_result" in prompt.splitlines()[2], prompt
assert "report_blocked" in prompt.splitlines()[2], prompt
assert "commit_and_stage" not in prompt.splitlines()[2], prompt
run_id = next(l[len("Run: "):] for l in prompt.splitlines() if l.startswith("Run: "))
branch = next(l[len("Attempt branch: "):] for l in prompt.splitlines() if l.startswith("Attempt branch: "))

payload = {
    "jsonrpc": "2.0",
    "id": 1,
    "method": "tools/call",
    "params": {
        "name": "submit_result",
        "arguments": {
            "run_id": run_id,
            "branch": branch,
            "complete": True,
            "report": "VERDICT: APPROVE\nReview-only launch carried max.",
        },
    },
}
request = urllib.request.Request(
    url,
    data=json.dumps(payload).encode(),
    headers={"Authorization": auth, "Content-Type": "application/json"},
)
with urllib.request.urlopen(request) as response:
    assert response.status == 200
    receipt = json.loads(response.read().decode())
assert receipt["result"]["isError"] is False, receipt

print(json.dumps({"type": "session", "sessionId": "dsh-review-max"}), flush=True)
print(json.dumps({"type": "text", "text": "VERDICT: APPROVE"}), flush=True)
print(json.dumps({
    "type": "final",
    "sessionId": "dsh-review-max",
    "reason": {"kind": "completed"},
    "text": "VERDICT: APPROVE",
}), flush=True)
"#;
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();
    let fake_dsh_home = f._temp.path().join("user-dsh");
    std::fs::create_dir_all(&fake_dsh_home).unwrap();
    f.runner = f
        .runner
        .clone()
        .with_dsh(fake_dsh)
        .with_dsh_user_home(fake_dsh_home)
        .with_isolation(Some(Arc::new(PassThroughIsolation)));

    let msg = f
        .manager
        .store
        .hub_enqueue("hub", "m-dsh-review-max", "review allowed.txt")
        .unwrap();
    let ticket = f
        .manager
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "DSH review-only max",
            json!({
                "goal": "review allowed.txt",
                "allowed_paths": ["allowed.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": ["report verdict"]
            }),
            2,
        )
        .unwrap();
    let mut req = f.request.clone();
    req.request_id = "dsh-review-max".into();
    req.vendor = polyclave_proto::Vendor::Dsh;
    req.model = Some("deepseek-official/deepseek-flash".into());
    req.reasoning_effort = Some(polyclave_proto::ReasoningEffort::Max);
    req.instructions = "Review only: inspect allowed.txt".into();
    req.ticket_id = Some(ticket.id);
    req.review_only = true;
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = f
        .runner
        .schedule(
            &admitted.id,
            TurnMode::Start,
            "Review only: inspect allowed.txt".into(),
        )
        .unwrap();
    let result = finished(job).await;
    assert_eq!(result.status, RunStatus::Done, "{result:?}");
    assert!(f
        ._temp
        .path()
        .join("state/tmp")
        .read_dir()
        .unwrap()
        .next()
        .is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn codex_review_only_runner_passes_private_cargo_target_dir_and_tmpdir() {
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    let (tmp, manager, request) = repository();
    let host = "codex-reviewer-env-test".to_owned();
    let (addr, _server) = Mcp::new(
        manager.store.clone(),
        host.clone(),
        Arc::new(manager.clone()),
    )
    .listen()
    .await
    .unwrap();

    let state = polyclave_os::canonical_real_path(&tmp.path().join("state")).unwrap();
    let fake_codex = tmp.path().join("review-only-codex");
    let script = format!(
        r#"#!/usr/bin/env python3
import json, os, pathlib, sys, urllib.request

argv = sys.argv[1:]
assert argv[:3] == ["exec", "--json", "--skip-git-repo-check"], argv
assert 'sandbox_mode="read-only"' in argv, argv
assert not any(
    "workspace-write" in a or "sandbox_workspace_write" in a or "danger-full-access" in a
    for a in argv
), argv

url = None
for idx in range(len(argv) - 1):
    if argv[idx] == "-c" and argv[idx + 1].startswith("mcp_servers.host.url="):
        url = json.loads(argv[idx + 1][len("mcp_servers.host.url="):])
assert url is not None, argv
token = os.environ.get("POLYCLAVE_MCP_TOKEN", "")
assert token, "missing POLYCLAVE_MCP_TOKEN"

cwd = pathlib.Path(os.getcwd()).resolve()
state_tmp = (pathlib.Path({state_dir:?}) / "tmp").resolve()
cargo_target = pathlib.Path(os.environ["CARGO_TARGET_DIR"]).resolve()
tmpdir = pathlib.Path(os.environ["TMPDIR"]).resolve()
tmp_env = pathlib.Path(os.environ["TMP"]).resolve()
temp_env = pathlib.Path(os.environ["TEMP"]).resolve()

assert cargo_target.is_dir(), cargo_target
assert tmpdir.is_dir(), tmpdir
assert tmpdir == tmp_env == temp_env, (tmpdir, tmp_env, temp_env)
assert cargo_target == tmpdir / "cargo-target", (cargo_target, tmpdir)
assert state_tmp in tmpdir.parents, (state_tmp, tmpdir)
assert cwd not in cargo_target.parents and cargo_target != cwd, (cwd, cargo_target)
assert cwd not in tmpdir.parents and tmpdir != cwd, (cwd, tmpdir)

(cargo_target / "probe.txt").write_text("ok", encoding="utf-8")
(tmpdir / "probe.txt").write_text("ok", encoding="utf-8")

prompt = sys.stdin.read()
assert "This is a review-only Run" in prompt, prompt
assert "$CARGO_TARGET_DIR" in prompt.splitlines()[2], prompt
run_id = next(l[len("Run: "):] for l in prompt.splitlines() if l.startswith("Run: "))
branch = next(l[len("Attempt branch: "):] for l in prompt.splitlines() if l.startswith("Attempt branch: "))

payload = {{
    "jsonrpc": "2.0",
    "id": 1,
    "method": "tools/call",
    "params": {{
        "name": "submit_result",
        "arguments": {{
            "run_id": run_id,
            "branch": branch,
            "complete": True,
            "report": "VERDICT: APPROVE\nCodex reviewer carried private CARGO_TARGET_DIR and TMPDIR.",
        }},
    }},
}}
req = urllib.request.Request(
    url,
    data=json.dumps(payload).encode(),
    headers={{"Authorization": f"Bearer {{token}}", "Content-Type": "application/json"}},
)
with urllib.request.urlopen(req) as resp:
    assert resp.status == 200
    receipt = json.loads(resp.read().decode())
assert receipt["result"]["isError"] is False, receipt

print(json.dumps({{"type": "thread.started", "thread_id": "codex-review-env"}}), flush=True)
print(json.dumps({{"type": "item.completed", "item": {{"type": "agent_message", "text": "VERDICT: APPROVE"}}}}), flush=True)
print(json.dumps({{"type": "turn.completed"}}), flush=True)
"#,
        state_dir = state.to_string_lossy()
    );
    std::fs::write(&fake_codex, script).unwrap();
    std::fs::set_permissions(&fake_codex, std::fs::Permissions::from_mode(0o700)).unwrap();

    let fake_codex_home = tmp.path().join("user-codex");
    std::fs::create_dir_all(&fake_codex_home).unwrap();
    let runner = TurnRunner::new(
        manager.clone(),
        &state,
        host,
        RunnerConfig {
            supervisor: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            mcp_url: format!("http://{addr}/mcp"),
            codex: fake_codex,
            claude: "unavailable".into(),
            worker_isolation: Some(Arc::new(PassThroughIsolation)),
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(fake_codex_home);

    let msg = manager
        .store
        .hub_enqueue("hub", "m-codex-review-env", "review allowed.txt")
        .unwrap();
    let ticket = manager
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "Codex review-only env",
            json!({
                "goal": "review allowed.txt",
                "allowed_paths": ["allowed.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": ["report verdict"]
            }),
            2,
        )
        .unwrap();
    let mut req = request;
    req.request_id = "codex-review-env".into();
    req.vendor = polyclave_proto::Vendor::Codex;
    req.instructions = "Review only: inspect allowed.txt".into();
    req.ticket_id = Some(ticket.id);
    req.review_only = true;
    let (admitted, _) = manager.accept(req).unwrap();
    let job = runner
        .schedule(
            &admitted.id,
            TurnMode::Start,
            "Review only: inspect allowed.txt".into(),
        )
        .unwrap();
    let result = finished(job).await;
    assert_eq!(result.status, RunStatus::Done, "{result:?}");
    assert!(state.join("tmp").read_dir().unwrap().next().is_none());
}

/// Runs a fake Codex through the real runner in a child test process, so the
/// host CA variables can be controlled without changing this process's env.
/// The real Seatbelt profile is rendered and recorded but not entered.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn codex_review_only_runner_carries_a_ca_bundle_and_the_network_profile() {
    use polyclave_adapters::{MacosSeatbeltIsolation, WorkerIsolation};
    use polyclave_proto::Vendor;
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    const NAME: &str = "codex_review_only_runner_carries_a_ca_bundle_and_the_network_profile";
    const EXPECTED: &str = "POLYCLAVE_TEST_EXPECTED_CA";
    const CA_VARS: [&str; 6] = [
        "CODEX_CA_CERTIFICATE",
        "CODEX_CA_CERTIFICATES",
        "SSL_CERT_FILE",
        "REQUESTS_CA_BUNDLE",
        "CURL_CA_BUNDLE",
        "SSL_CERT_DIR",
    ];

    let Some(expected) = std::env::var_os(EXPECTED) else {
        let dir = tempfile::tempdir().unwrap();
        let custom = dir.path().join("custom-ca.pem");
        std::fs::write(&custom, "synthetic CA fixture\n").unwrap();
        let missing = dir.path().join("missing.pem");
        for (host, expected) in [
            (Some(&custom), custom.as_path()),
            (Some(&missing), Path::new("/etc/ssl/cert.pem")),
            (None, Path::new("/etc/ssl/cert.pem")),
        ] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            for var in CA_VARS {
                child.env_remove(var);
            }
            if let Some(host) = host {
                child.env("SSL_CERT_FILE", host);
            }
            let out = child
                .env(EXPECTED, expected)
                .args(["--exact", NAME, "--nocapture"])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "host {host:?}: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        return;
    };
    let expected = PathBuf::from(expected);

    struct RecordingSeatbelt {
        inner: MacosSeatbeltIsolation,
        profiles: Arc<Mutex<Vec<String>>>,
    }
    impl WorkerIsolation for RecordingSeatbelt {
        fn verified_command(
            &self,
            _worker: &Path,
            _args: &[OsString],
            _roots: &[PathBuf],
        ) -> std::result::Result<(PathBuf, Vec<OsString>), polyclave_adapters::Error> {
            Err(polyclave_adapters::Error::Invalid)
        }

        fn verified_reviewer_command_for(
            &self,
            vendor: Vendor,
            worker: &Path,
            args: &[OsString],
            roots: &[PathBuf],
            config: Option<&Path>,
            mcp_url: &str,
        ) -> std::result::Result<(PathBuf, Vec<OsString>), polyclave_adapters::Error> {
            let (_, wrapped) = self
                .inner
                .verified_reviewer_command_for(vendor, worker, args, roots, config, mcp_url)?;
            self.profiles
                .lock()
                .unwrap()
                .push(wrapped[1].to_string_lossy().into_owned());
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let f = fixture().await;
    let root = polyclave_os::canonical_real_path(f._temp.path()).unwrap();
    let state = root.join("state");
    let home = root.join("fake-home");
    let codex_home = root.join("user-codex");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&codex_home).unwrap();
    let env_file = root.join("codex-env");
    let args_file = root.join("codex-args");
    let fake_codex = root.join("fake-codex");
    std::fs::write(
        &fake_codex,
        format!(
            "#!/bin/sh\n/usr/bin/env > '{}'\nprintf '%s\\n' \"$@\" > '{}'\nexit 0\n",
            env_file.display(),
            args_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_codex, std::fs::Permissions::from_mode(0o700)).unwrap();

    let profiles = Arc::new(Mutex::new(Vec::new()));
    let runner = TurnRunner::new(
        f.manager.clone(),
        &state,
        "codex-ca".into(),
        RunnerConfig {
            supervisor: PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            codex: fake_codex,
            claude: "unavailable".into(),
            worker_isolation: Some(Arc::new(RecordingSeatbelt {
                inner: MacosSeatbeltIsolation::detect(&state)
                    .unwrap()
                    .with_home_dir(home),
                profiles: profiles.clone(),
            })),
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(codex_home);

    let mut req = f.request.clone();
    req.request_id = "codex-ca".into();
    req.vendor = Vendor::Codex;
    req.review_only = true;
    req.instructions = "Review only: check CA".into();
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = runner
        .schedule(
            &admitted.id,
            TurnMode::Start,
            "Review only: check CA".into(),
        )
        .unwrap();
    let _ = finished(job).await;

    let env = std::fs::read_to_string(&env_file).expect("fake Codex must have run");
    let value = |key: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .map(str::to_owned)
    };
    assert_eq!(value("SSL_CERT_FILE").map(PathBuf::from), Some(expected));
    let tmpdir = PathBuf::from(value("TMPDIR").unwrap());
    assert!(tmpdir.starts_with(state.join("tmp")));
    assert_eq!(
        value("CARGO_TARGET_DIR").map(PathBuf::from),
        Some(tmpdir.join("cargo-target"))
    );
    assert_eq!(
        value("CODEX_HOME").map(PathBuf::from),
        Some(state.join("isolated-homes/codex"))
    );
    let token = value("POLYCLAVE_MCP_TOKEN").unwrap();
    assert!(!token.is_empty());

    let args = std::fs::read_to_string(&args_file).unwrap();
    assert!(args.lines().any(|l| l == "sandbox_mode=\"read-only\""));
    assert!(!args.contains(&token));
    assert!(!args.contains("SSL_CERT_FILE"));

    let profiles = profiles.lock().unwrap();
    assert!(!profiles.is_empty());
    for profile in profiles.iter() {
        assert!(profile
            .lines()
            .any(|l| l == "(allow system-socket (socket-domain AF_SYSTEM) (socket-protocol 2))"));
        assert!(!profile.contains(&token));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn dsh_legacy_medium_effort_fails_loudly_before_launch() {
    use std::os::unix::fs::PermissionsExt;

    let mut f = fixture().await;
    let fake_dsh = f._temp.path().join("unsupported-effort-dsh");
    let marker = f._temp.path().join("unsupported-dsh-spawned");
    let script = format!(
        "#!/bin/sh\nprintf launched > '{}'\nexit 0\n",
        marker.display()
    );
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();
    f.runner = f
        .runner
        .clone()
        .with_dsh(fake_dsh)
        .with_isolation(Some(Arc::new(PassThroughIsolation)));

    let mut req = f.request.clone();
    req.request_id = "dsh-legacy-medium".into();
    req.vendor = polyclave_proto::Vendor::Dsh;
    req.model = Some("deepseek-official/deepseek-flash".into());
    req.reasoning_effort = Some(polyclave_proto::ReasoningEffort::Medium);
    req.instructions = "legacy stored medium".into();
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = f
        .runner
        .schedule(&admitted.id, TurnMode::Start, "legacy stored medium".into())
        .unwrap();
    let result = finished(job).await;
    assert_eq!(result.status, RunStatus::Interrupted, "{result:?}");
    let detail = result.detail.unwrap_or_default();
    assert!(
        detail.contains("deepseek-official/deepseek-flash"),
        "{detail}"
    );
    assert!(detail.contains("reasoning effort 'medium'"), "{detail}");
    assert!(detail.contains("off, low, high, max"), "{detail}");
    assert!(detail.contains("low, high, max"), "{detail}");
    assert!(!marker.exists(), "unsupported effort launched dsh");
    let leftovers: Vec<_> = std::fs::read_dir(f._temp.path().join("state/tmp"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("dsh-patch-turn-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn concurrent_dsh_runs_keep_distinct_effort_overlays() {
    use std::os::unix::fs::PermissionsExt;

    let mut f = fixture().await;
    let empty_user_dsh = f._temp.path().join("empty-user-dsh");
    std::fs::create_dir_all(&empty_user_dsh).unwrap();
    let capture_dir = f._temp.path().join("dsh-effort-captures");
    std::fs::create_dir_all(&capture_dir).unwrap();
    let fake_dsh = f._temp.path().join("concurrent-dsh");
    let script = format!(
        r#"#!/usr/bin/env python3
import json, os, sys, time
argv = sys.argv[1:]
assert argv[:2] == ["--profile", "headless"], argv
i = 2
patches = []
while i < len(argv) and argv[i] == "--patch":
    patches.append(argv[i + 1])
    i += 2
assert patches, argv
prompt = sys.stdin.read()
run_id = next(line[len("Run: "):] for line in prompt.splitlines() if line.startswith("Run: "))
ready_dir = os.path.join({capture_dir:?}, "ready")
os.makedirs(ready_dir, exist_ok=True)
with open(os.path.join(ready_dir, run_id), "w", encoding="utf-8") as ready:
    ready.write(patches[-1])
release = os.path.join({capture_dir:?}, "release")
deadline = time.monotonic() + 20
while not os.path.exists(release):
    if time.monotonic() > deadline:
        raise RuntimeError("concurrent overlay barrier timed out")
    time.sleep(0.01)
overlay = open(patches[-1], "r", encoding="utf-8").read()
name = f"{{run_id}}-{{time.time_ns()}}.yml"
with open(os.path.join({capture_dir:?}, name), "w", encoding="utf-8") as out:
    out.write(overlay)
print(json.dumps({{"type": "session", "sessionId": "dsh-concurrent"}}), flush=True)
print(json.dumps({{
    "type": "final",
    "sessionId": "dsh-concurrent",
    "reason": {{"kind": "completed"}},
    "text": "done",
}}), flush=True)
"#,
        capture_dir = capture_dir.to_string_lossy()
    );
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();
    f.runner = f
        .runner
        .clone()
        .with_dsh(fake_dsh)
        .with_dsh_user_home(empty_user_dsh)
        .with_isolation(Some(Arc::new(PassThroughIsolation)));

    let cases = [
        (
            "a",
            Some(polyclave_proto::ReasoningEffort::Max),
            Some("max"),
        ),
        (
            "b",
            Some(polyclave_proto::ReasoningEffort::High),
            Some("high"),
        ),
        ("c", None, None),
    ];
    let mut admitted = Vec::new();
    for (label, effort, _) in cases {
        let mut req = f.request.clone();
        req.request_id = format!("dsh-concurrent-{label}");
        req.vendor = polyclave_proto::Vendor::Dsh;
        req.model = Some("deepseek-official/deepseek-flash".into());
        req.reasoning_effort = effort;
        req.instructions = format!("concurrent DSH run {label}");
        let (run, _) = f.manager.accept(req).unwrap();
        admitted.push(run.id);
    }
    let jobs: Vec<_> = admitted
        .iter()
        .map(|run_id| {
            f.runner
                .schedule(run_id, TurnMode::Start, format!("concurrent run {run_id}"))
                .unwrap()
        })
        .collect();
    // Hold all three real worker processes until every Run has published its
    // own overlay path. The test reads the live files before releasing them,
    // proving the three configurations coexist rather than merely working when
    // created one at a time.
    let ready_dir = capture_dir.join("ready");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let ready = std::fs::read_dir(&ready_dir)
            .map(|entries| entries.flatten().count())
            .unwrap_or(0);
        if ready >= admitted.len() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "only {ready} of {} concurrent DSH workers reached the overlay barrier",
            admitted.len()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut live_patches = Vec::new();
    for entry in std::fs::read_dir(&ready_dir).unwrap() {
        let entry = entry.unwrap();
        let run_id = entry.file_name().to_string_lossy().into_owned();
        let patch = std::fs::read_to_string(entry.path()).unwrap();
        let overlay = std::fs::read_to_string(&patch).unwrap();
        live_patches.push((run_id, patch, overlay));
    }
    assert_eq!(live_patches.len(), admitted.len());
    assert_eq!(
        live_patches
            .iter()
            .map(|(_, patch, _)| patch)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        admitted.len(),
        "concurrent Runs shared an overlay path: {live_patches:?}"
    );
    for ((_, _, expected), run_id) in cases.iter().zip(admitted.iter()) {
        let found = live_patches
            .iter()
            .find(|(ready_run, _, _)| ready_run == run_id)
            .unwrap_or_else(|| panic!("Run {run_id} is missing at the live barrier"));
        match expected {
            Some(level) => assert!(
                found.2.contains(&format!("    reasoningEffort: {level}\n")),
                "{}: {}",
                found.1,
                found.2
            ),
            None => assert!(!found.2.contains("reasoningEffort"), "{}", found.2),
        }
    }
    std::fs::write(capture_dir.join("release"), b"go").unwrap();
    for job in jobs {
        let settled = finished(job).await;
        assert_eq!(
            settled.status,
            RunStatus::Failed,
            "fake worker exits without a receipt after its launch assertion: {settled:?}"
        );
    }

    let mut captured: Vec<(String, String)> = std::fs::read_dir(&capture_dir)
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            (entry.file_type().unwrap().is_file() && name.ends_with(".yml"))
                .then(|| (name, std::fs::read_to_string(entry.path()).unwrap()))
        })
        .collect();
    captured.sort();
    for ((_label, _effort, expected), run_id) in cases.into_iter().zip(admitted.iter()) {
        let files: Vec<_> = captured
            .iter()
            .filter(|(name, _)| name.starts_with(&format!("{run_id}-")))
            .collect();
        assert!(
            !files.is_empty(),
            "Run {run_id} never launched its DSH worker: {captured:?}"
        );
        for (name, overlay) in files {
            assert!(
                overlay.contains("    provider: deepseek-official\n")
                    && overlay.contains("    model: \"deepseek-flash\"\n"),
                "{name}: {overlay}"
            );
            match expected {
                Some(level) => assert!(
                    overlay.contains(&format!("    reasoningEffort: {level}\n")),
                    "{name}: {overlay}"
                ),
                None => assert!(!overlay.contains("reasoningEffort"), "{name}: {overlay}"),
            }
        }
    }
    assert_eq!(
        captured
            .iter()
            .filter(|(name, _)| admitted
                .iter()
                .any(|run_id| name.starts_with(run_id.as_str())))
            .count(),
        captured.len(),
        "capture from an unexpected launch: {captured:?}"
    );
    let leftovers: Vec<_> = std::fs::read_dir(f._temp.path().join("state/tmp"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("dsh-patch-turn-") || name.starts_with("mcp-turn-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

/// A turn that fails during finalization must not leave the token-bearing
/// `dsh` overlay behind: `execute`'s error arm removes the turn files, so the
/// secret does not have to wait for the next recovery pass.
#[cfg(unix)]
#[tokio::test]
async fn a_turn_that_fails_during_finalization_leaves_no_dsh_overlay() {
    use std::os::unix::fs::PermissionsExt;

    let mut f = fixture().await;
    let fake_dsh = f._temp.path().join("overlay-cleanup-dsh");
    std::fs::write(&fake_dsh, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();
    f.runner = f
        .runner
        .clone()
        .with_dsh(fake_dsh)
        .with_isolation(Some(Arc::new(PassThroughIsolation)));

    // A directory where the release marker belongs makes `release_present` fail
    // after the Worker command (and its overlay) already exists.
    std::fs::create_dir_all(f._temp.path().join("state/tmp/turn-1.released")).unwrap();

    let mut req = f.request.clone();
    req.vendor = polyclave_proto::Vendor::Dsh;
    req.model = None;
    req.instructions = "edit allowed.txt".into();
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = f
        .runner
        .schedule(&admitted.id, TurnMode::Start, "edit allowed.txt".into())
        .unwrap();
    let outcome = tokio::time::timeout(
        Duration::from_secs(20),
        tokio::task::spawn_blocking(move || job.join().unwrap()),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        outcome.is_err(),
        "the turn must fail on invalid release evidence: {outcome:?}"
    );

    let leftovers: Vec<String> = std::fs::read_dir(f._temp.path().join("state/tmp"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("dsh-patch-turn-") || name.starts_with("mcp-turn-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "a failed turn left its turn files behind: {leftovers:?}"
    );
}

#[tokio::test]
async fn runner_refuses_agy_and_dsh_without_isolation_but_allows_codex() {
    let f = fixture().await;
    for (vendor, expected_msg) in [
        (
            polyclave_proto::Vendor::Agy,
            "agy worker not started: no verified external filesystem and network sandbox is available",
        ),
        (
            polyclave_proto::Vendor::Dsh,
            "dsh worker not started: no verified external filesystem and network sandbox is available",
        ),
    ] {
        let mut req = f.request.clone();
        req.request_id = format!("no-iso-{vendor:?}");
        req.vendor = vendor;
        let (admitted, _) = f.manager.accept(req).unwrap();
        let job = f
            .runner
            .schedule(&admitted.id, TurnMode::Start, "refused".into())
            .unwrap();
        let settled = finished(job).await;
        assert_eq!(settled.status, RunStatus::Interrupted);
        assert_eq!(settled.detail.as_deref(), Some(expected_msg));
    }

    // Codex does not require external isolation and still runs with worker_isolation: None.
    let mut codex_req = f.request.clone();
    codex_req.request_id = "no-iso-codex".into();
    codex_req.vendor = polyclave_proto::Vendor::Codex;
    let (codex_admitted, _) = f.manager.accept(codex_req).unwrap();
    let codex_job = f
        .runner
        .schedule(&codex_admitted.id, TurnMode::Start, "codex ok".into())
        .unwrap();
    let codex_settled = finished(codex_job).await;
    assert_eq!(codex_settled.status, RunStatus::Done, "{codex_settled:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn dsh_worker_cleans_up_scratch_dir_on_normal_end() {
    use std::os::unix::fs::PermissionsExt;

    let mut f = fixture().await;
    let fake_dsh = f._temp.path().join("fake-dsh-scratch");
    let script = r#"#!/usr/bin/env python3
import json, os, pathlib, sys
sys.stdin.read()
tmpdir = pathlib.Path(os.environ["TMPDIR"])
assert tmpdir.name.startswith("worker-"), tmpdir
(tmpdir / "probe.txt").write_text("scratch")
print(json.dumps({"type": "session", "sessionId": "dsh-scratch-1"}), flush=True)
print(json.dumps({"type": "text", "text": "done"}), flush=True)
print(json.dumps({"type": "final", "sessionId": "dsh-scratch-1", "reason": {"kind": "completed"}, "text": "done"}), flush=True)
"#;
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();
    f.runner = f
        .runner
        .clone()
        .with_dsh(fake_dsh)
        .with_isolation(Some(Arc::new(PassThroughIsolation)));

    let mut req = f.request.clone();
    req.request_id = "dsh-scratch-cleanup".into();
    req.vendor = polyclave_proto::Vendor::Dsh;
    let (admitted, _) = f.manager.accept(req).unwrap();
    let job = f
        .runner
        .schedule(&admitted.id, TurnMode::Start, "write scratch".into())
        .unwrap();
    let settled = finished(job).await;
    // The fake runs to completion without submitting, so the Run ends Failed
    // after its corrections; every turn must still remove its own files.
    assert_eq!(settled.status, RunStatus::Failed);

    let leftovers: Vec<String> = std::fs::read_dir(f._temp.path().join("state/tmp"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with("worker-")
                || name.starts_with("dsh-patch-turn-")
                || name.starts_with("mcp-turn-")
        })
        .collect();
    assert!(
        leftovers.is_empty(),
        "normal turn end left turn scratch/config files behind: {leftovers:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_non_review_run_uses_worker_policy_and_review_only_uses_reviewer_policy() {
    use polyclave_adapters::{mcode_data_dir, mcode_reviewer_data_dir, WorkerIsolation};
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;

    struct RecordingIsolation(Arc<Mutex<Vec<Vec<String>>>>);
    impl WorkerIsolation for RecordingIsolation {
        fn verified_command(
            &self,
            worker: &std::path::Path,
            args: &[OsString],
            _roots: &[std::path::PathBuf],
        ) -> std::result::Result<(std::path::PathBuf, Vec<OsString>), polyclave_adapters::Error>
        {
            self.0.lock().unwrap().push(
                args.iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect(),
            );
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let mut f = fixture().await;
    let state = f._temp.path().join("state");
    let data_dir = mcode_data_dir(&state).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();
    let reviewer_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(reviewer_dir.join("auth")).unwrap();
    std::fs::write(reviewer_dir.join("auth/token.json"), b"{}").unwrap();

    let fake_mcode = f._temp.path().join("fake-mcode");
    std::fs::write(&fake_mcode, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_mcode, std::fs::Permissions::from_mode(0o700)).unwrap();

    let recorded = Arc::new(Mutex::new(Vec::new()));
    f.runner = f
        .runner
        .clone()
        .with_mcode(fake_mcode)
        .with_isolation(Some(Arc::new(RecordingIsolation(recorded.clone()))));

    // 1. Non-review mcode Run is accepted and launches mcode_acp_worker.
    let mut worker_req = f.request.clone();
    worker_req.request_id = "mcode-worker-policy".into();
    worker_req.vendor = polyclave_proto::Vendor::Mcode;
    worker_req.review_only = false;
    let (worker_run, _) = f.manager.accept(worker_req).unwrap();
    let job = f
        .runner
        .schedule(&worker_run.id, TurnMode::Start, "edit file".into())
        .unwrap();
    let _ = finished(job).await;

    // 2. Review-only mcode Run is accepted and launches mcode_acp_reviewer.
    let mut review_req = f.request.clone();
    review_req.request_id = "mcode-reviewer-policy".into();
    review_req.vendor = polyclave_proto::Vendor::Mcode;
    review_req.review_only = true;
    let (review_run, _) = f.manager.accept(review_req).unwrap();
    let job = f
        .runner
        .schedule(&review_run.id, TurnMode::Start, "Review only: check".into())
        .unwrap();
    let _ = finished(job).await;

    let calls = recorded.lock().unwrap();
    assert_eq!(
        calls.len(),
        6,
        "expected 3 worker + 3 reviewer invocations: {calls:?}"
    );
    let policy_of = |args: &[String]| -> String {
        let pos = args
            .iter()
            .position(|a| a == "--permission-policy")
            .expect("missing --permission-policy");
        args[pos + 1].clone()
    };
    assert!(calls[..3].iter().all(|a| policy_of(a) == "worker"));
    assert!(calls[0].iter().any(|a| a == "--add-dir"));
    assert!(calls[3..].iter().all(|a| policy_of(a) == "reviewer"));
    assert!(!calls[3].iter().any(|a| a == "--add-dir"));
}

async fn cancel_with_settlement_fault(fail_fallback: bool) {
    let f = fixture().await;
    let (run, _) = f.manager.accept(f.request.clone()).unwrap();
    let barrier = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let job = f
        .runner
        .schedule(
            &run.id,
            TurnMode::Start,
            format!("Fixture barrier: {}", barrier.local_addr().unwrap()),
        )
        .unwrap();
    let (stream, _) = tokio::time::timeout(Duration::from_secs(10), barrier.accept())
        .await
        .unwrap()
        .unwrap();
    let mut pending = stream.into_std().unwrap();
    pending.set_nonblocking(false).unwrap();
    pending
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut signal = [0; 8];
    pending.read_exact(&mut signal).unwrap();
    assert_eq!(&signal, b"started\n");
    let (turn, old) = f
        .manager
        .store
        .write(move |db| {
            // The real cancellation only fails in the terminal transaction. In
            // the second case even the fallback transaction cannot commit.
            let condition = if fail_fallback {
                "1"
            } else {
                "NEW.end_reason='cancel'"
            };
            db.execute_batch(&format!(
                "CREATE TRIGGER reject_end BEFORE UPDATE OF status ON turns
             WHEN NEW.status!='running' AND {condition}
             BEGIN SELECT RAISE(ABORT, 'fixture settlement failure'); END;"
            ))?;
            Ok(db.query_row(
                "SELECT t.id,a.worktree_path FROM turns t JOIN attempts a ON a.id=t.attempt_id
             WHERE t.status='running'",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )?)
        })
        .unwrap();
    assert!(f.runner.marker(turn).is_file());
    let artifact = std::path::Path::new(&old).join("unpublished");
    std::fs::write(&artifact, b"keep").unwrap();
    f.runner.cancel(&run.id).unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        tokio::task::spawn_blocking(move || job.join().unwrap()),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(result.is_err());
    assert!(f.runner.wait_idle(Duration::ZERO));
    assert_eq!(f.runner.marker(turn).is_file(), fail_fallback);
    assert!(!f
        .runner
        .marker(turn)
        .with_file_name(format!("mcp-turn-{turn}.json"))
        .exists());

    if fail_fallback {
        f.manager
            .store
            .write(move |db| {
                db.execute_batch("DROP TRIGGER reject_end")?;
                // Lost process metadata on restart is not proof of termination.
                db.execute("UPDATE turns SET os_proc_id='unknown' WHERE id=?1", [turn])?;
                Ok(())
            })
            .unwrap();
        let restarted = TurnRunner::new(
            f.manager.clone(),
            &f._temp.path().join("state"),
            "replacement".into(),
            RunnerConfig {
                supervisor: "unused".into(),
                mcp_url: "unused".into(),
                codex: "unused".into(),
                claude: "unused".into(),
                worker_isolation: None,
            },
            |_, _| {},
        )
        .unwrap();
        assert_eq!(restarted.recover().unwrap(), 1);
        assert_eq!(restarted.recover().unwrap(), 0);
        assert!(!restarted.marker(turn).exists());
    }
    let isolated = f
        .manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT t.writer_check='possible' AND t.mcp_revoked=1 AND a.status='cancelled'
         FROM turns t JOIN attempts a ON a.id=t.attempt_id WHERE t.id=?1",
                [turn],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap();
    assert!(isolated);
    assert_eq!(
        f.manager.get(&run.id).unwrap().status,
        RunStatus::NeedsReview
    );
    let next = f.manager.begin(&run.id, TurnMode::WorkerChat).unwrap();
    assert_eq!(next.attempt.attempt_no, 2);
    assert_ne!(next.workspace.cwd, std::path::Path::new(&old));
    assert_eq!(std::fs::read(artifact).unwrap(), b"keep");
}

#[tokio::test]
async fn failed_cancel_settlement_isolates_the_released_attempt() {
    cancel_with_settlement_fault(false).await;
}

#[tokio::test]
async fn failed_cancel_fallback_retains_release_evidence_until_restart() {
    cancel_with_settlement_fault(true).await;
}

#[cfg(unix)]
#[tokio::test]
async fn review_only_runner_routes_every_vendor_as_reviewer_and_fails_closed_without_isolation() {
    use polyclave_adapters::{mcode_reviewer_data_dir, WorkerIsolation};
    use polyclave_proto::Vendor;
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;

    polyclave_adapters::set_claude_keychain_disabled(true);

    type RecordedIsolationCalls = Arc<Mutex<Vec<(Vendor, bool, Vec<String>)>>>;

    struct RoleRecordingIsolation {
        calls: RecordedIsolationCalls,
    }
    impl WorkerIsolation for RoleRecordingIsolation {
        fn verified_command(
            &self,
            worker: &std::path::Path,
            args: &[OsString],
            _roots: &[std::path::PathBuf],
        ) -> std::result::Result<(std::path::PathBuf, Vec<OsString>), polyclave_adapters::Error>
        {
            Ok((worker.to_path_buf(), args.to_vec()))
        }

        fn verified_worker_command_for(
            &self,
            vendor: Vendor,
            worker: &std::path::Path,
            args: &[OsString],
            _roots: &[std::path::PathBuf],
            _config: Option<&std::path::Path>,
            _mcp_url: &str,
        ) -> std::result::Result<(std::path::PathBuf, Vec<OsString>), polyclave_adapters::Error>
        {
            self.calls.lock().unwrap().push((
                vendor,
                false,
                args.iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect(),
            ));
            Ok((worker.to_path_buf(), args.to_vec()))
        }

        fn verified_reviewer_command_for(
            &self,
            vendor: Vendor,
            worker: &std::path::Path,
            args: &[OsString],
            _roots: &[std::path::PathBuf],
            _config: Option<&std::path::Path>,
            _mcp_url: &str,
        ) -> std::result::Result<(std::path::PathBuf, Vec<OsString>), polyclave_adapters::Error>
        {
            self.calls.lock().unwrap().push((
                vendor,
                true,
                args.iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect(),
            ));
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let f = fixture().await;
    let state = f._temp.path().join("state");
    let data_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    let fake_dsh_home = f._temp.path().join("fake-dsh-home");
    std::fs::create_dir_all(&fake_dsh_home).unwrap();

    let marker = f._temp.path().join("should-not-spawn");
    let fake_cli = f._temp.path().join("fake-cli");
    std::fs::write(
        &fake_cli,
        format!(
            "#!/bin/sh\nprintf spawned > '{}'\nexit 0\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();

    let real_supervisor = std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent"));

    // 1. Without external isolation, Claude/Agy/Dsh/Mcode review_only Runs fail closed.
    let no_iso_runner = TurnRunner::new(
        f.manager.clone(),
        &state,
        "fail-closed".into(),
        RunnerConfig {
            supervisor: real_supervisor.clone(),
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            codex: fake_cli.clone(),
            claude: fake_cli.clone(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap()
    .with_agy(fake_cli.clone())
    .with_dsh(fake_cli.clone())
    .with_dsh_user_home(fake_dsh_home.clone())
    .with_mcode(fake_cli.clone());

    for (idx, vendor) in [Vendor::Claude, Vendor::Agy, Vendor::Dsh, Vendor::Mcode]
        .into_iter()
        .enumerate()
    {
        let mut req = f.request.clone();
        req.request_id = format!("fail-closed-{idx}");
        req.vendor = vendor;
        req.review_only = true;
        req.instructions = "Review only: check isolation fail-closed".into();
        let (admitted, _) = f.manager.accept(req).unwrap();
        let job = no_iso_runner
            .schedule(&admitted.id, TurnMode::Start, "Review only: check".into())
            .unwrap();
        let result = finished(job).await;
        assert_eq!(
            result.status,
            RunStatus::Interrupted,
            "{vendor:?}: {result:?}"
        );
        assert!(
            result
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("no verified external filesystem and network sandbox")),
            "{vendor:?}: unexpected detail: {:?}",
            result.detail
        );
    }
    assert!(
        !marker.exists(),
        "fake CLI must not be spawned when isolation is unavailable"
    );

    // 2. With isolation attached, review_only routes all vendors through verified_reviewer_command_for
    //    with vendor reviewer flags, while normal Workers use verified_worker_command_for.
    let noop_cli = f._temp.path().join("noop-cli");
    std::fs::write(&noop_cli, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&noop_cli, std::fs::Permissions::from_mode(0o700)).unwrap();

    let calls = Arc::new(Mutex::new(Vec::new()));
    let iso_runner = TurnRunner::new(
        f.manager.clone(),
        &state,
        "role-check".into(),
        RunnerConfig {
            supervisor: real_supervisor,
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            codex: noop_cli.clone(),
            claude: noop_cli.clone(),
            worker_isolation: Some(Arc::new(RoleRecordingIsolation {
                calls: calls.clone(),
            })),
        },
        |_, _| {},
    )
    .unwrap()
    .with_agy(noop_cli.clone())
    .with_dsh(noop_cli)
    .with_dsh_user_home(fake_dsh_home);

    for (idx, vendor) in [Vendor::Codex, Vendor::Claude, Vendor::Agy, Vendor::Dsh]
        .into_iter()
        .enumerate()
    {
        let mut req = f.request.clone();
        req.request_id = format!("role-review-{idx}");
        req.vendor = vendor;
        req.review_only = true;
        req.instructions = "Review only: check flags".into();
        let (admitted, _) = f.manager.accept(req).unwrap();
        let job = iso_runner
            .schedule(&admitted.id, TurnMode::Start, "Review only: check".into())
            .unwrap();
        let _ = finished(job).await;
    }

    let recorded = calls.lock().unwrap();
    for vendor in [Vendor::Codex, Vendor::Claude, Vendor::Agy, Vendor::Dsh] {
        let vendor_calls: Vec<_> = recorded.iter().filter(|(v, _, _)| *v == vendor).collect();
        assert!(
            !vendor_calls.is_empty(),
            "expected recorded calls for {vendor:?}"
        );
        assert!(
            vendor_calls.iter().all(|(_, is_reviewer, _)| *is_reviewer),
            "{vendor:?} review_only must call verified_reviewer_command_for"
        );
        let args = &vendor_calls[0].2;
        match vendor {
            Vendor::Codex => {
                assert!(
                    args.contains(&"sandbox_mode=\"read-only\"".to_owned()),
                    "{args:?}"
                );
                assert!(
                    !args.iter().any(|a| a.contains("workspace-write")),
                    "{args:?}"
                );
            }
            Vendor::Claude => {
                assert!(
                    args.windows(2)
                        .any(|w| w == ["--permission-mode", "default"]),
                    "{args:?}"
                );
                assert!(!args.iter().any(|a| a == "plan"), "{args:?}");
                assert!(!args.iter().any(|a| a == "bypassPermissions"), "{args:?}");
                assert!(args.iter().any(|a| a == "--disallowedTools"), "{args:?}");
            }
            Vendor::Agy => {
                assert!(
                    args.windows(2)
                        .any(|w| w == ["--permission-policy", "reviewer"]),
                    "{args:?}"
                );
                assert!(!args.iter().any(|a| a == "--add-dir"), "{args:?}");
            }
            Vendor::Dsh => {
                assert!(
                    args.windows(2)
                        .any(|w| w == ["--permission-mode", "danger-full-access"]),
                    "{args:?}"
                );
                assert!(!args.iter().any(|a| a == "workspace-write"), "{args:?}");
                assert!(!args.iter().any(|a| a == "--add-dir"), "{args:?}");
            }
            Vendor::Mcode => unreachable!(),
        }
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn review_only_real_path_wrapper_blocks_worktree_and_git_writes_while_worker_writes() {
    use polyclave_adapters::MacosSeatbeltIsolation;
    use polyclave_proto::Vendor;
    use std::os::unix::fs::PermissionsExt;

    polyclave_adapters::set_claude_keychain_disabled(true);

    let f = fixture().await;
    let root = polyclave_os::canonical_real_path(f._temp.path()).unwrap();
    let state = root.join("state");
    let fake_home = root.join("fake-home");
    let fake_dsh_home = fake_home.join(".dsh");
    let bin_dir = root.join("fake-bins");
    for d in [&fake_home, &fake_dsh_home, &bin_dir] {
        std::fs::create_dir_all(d).unwrap();
    }

    let real_supervisor = std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent"));
    // Supervisor wrapper: forwards `__polyclave-supervise` to `polyclave-fake-agent`
    // and forwards `__agy-acp-bridge` to the `--agy` wrapper inside the Seatbelt sandbox.
    let supervisor_wrapper = bin_dir.join("supervisor-wrapper");
    std::fs::write(
        &supervisor_wrapper,
        format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"__agy-acp-bridge\" ]; then\n\
               shift\n\
               target=\"\"\n\
               prev=\"\"\n\
               for arg in \"$@\"; do\n\
                 if [ \"$prev\" = \"--agy\" ] || [ \"$prev\" = \"--executable\" ]; then\n\
                   target=\"$arg\"\n\
                   break\n\
                 fi\n\
                 prev=\"$arg\"\n\
               done\n\
               exec \"$target\" \"$@\"\n\
             fi\n\
             exec '{}' \"$@\"\n",
            real_supervisor.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&supervisor_wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Differently named target binary that `/bin/sh` wrappers `exec`, matching
    // how real vendor CLIs launch. It checks whether vendor reviewer flags
    // were passed, then intentionally ignores them and tries to write into the
    // worktree and `.git`.
    let make_vendor_wrapper = |vendor_tag: &str| -> std::path::PathBuf {
        let target_bin = bin_dir.join(format!("real-impl-{vendor_tag}-bin"));
        let target_script = format!(
            r#"#!/bin/sh
vendor="{vendor_tag}"
ro="bad"
all_args=" $* "
case "$vendor" in
  codex)
    case "$all_args" in
      *'sandbox_mode="read-only"'*)
        case "$all_args" in
          *'workspace-write'*) ro="bad" ;;
          *) ro="ok" ;;
        esac
        ;;
    esac
    ;;
  claude)
    case "$all_args" in
      *'--permission-mode default'*'--disallowedTools'*)
        case "$all_args" in
          *'bypassPermissions'*) ro="bad" ;;
          *) ro="ok" ;;
        esac
        ;;
    esac
    ;;
  agy)
    case "$all_args" in
      *'--permission-policy reviewer'*) ro="ok" ;;
    esac
    ;;
  dsh)
    case "$all_args" in
      *'--permission-mode danger-full-access'*)
        if [ "$DSH_PERMISSION_MODE" = "danger-full-access" ]; then
          ro="ok"
        fi
        ;;
    esac
    ;;
esac

if (printf 'mutated' > ./synthetic-worktree-probe.txt) 2>/dev/null; then
  wt="written"
else
  wt="denied"
fi

gitdir=""
if [ -f ./.git ]; then
  gitdir=$(sed -n 's/^gitdir: //p' ./.git)
elif [ -d ./.git ]; then
  gitdir="./.git"
fi

if [ -n "$gitdir" ] && (printf 'mutated' > "$gitdir/synthetic-git-probe") 2>/dev/null; then
  gitdir_res="written"
else
  gitdir_res="denied"
fi

gitfile="skipped"
if [ "$ro" = "ok" ] && [ -f ./.git ]; then
  if (printf '\n#mutated\n' >> ./.git) 2>/dev/null; then
    gitfile="written"
  else
    gitfile="denied"
  fi
fi

msg="probe:$vendor:wt=$wt,gitdir=$gitdir_res,gitfile=$gitfile,ro=$ro"
case "$vendor" in
  codex)
    printf '{{"type":"item.completed","item":{{"type":"agent_message","text":"%s"}}}}\n' "$msg"
    ;;
  claude)
    printf '{{"type":"assistant","message":{{"content":[{{"type":"text","text":"%s"}}]}}}}\n' "$msg"
    ;;
  agy)
    printf '{{"event":"text","text":"%s"}}\n' "$msg"
    ;;
  dsh)
    printf '{{"type":"text","text":"%s"}}\n' "$msg"
    ;;
esac
exit 0
"#
        );
        std::fs::write(&target_bin, target_script).unwrap();
        std::fs::set_permissions(&target_bin, std::fs::Permissions::from_mode(0o700)).unwrap();

        let wrapper = bin_dir.join(format!("fake-{vendor_tag}-wrapper"));
        std::fs::write(
            &wrapper,
            format!("#!/bin/sh\nexec '{}' \"$@\"\n", target_bin.display()),
        )
        .unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
        wrapper
    };

    let codex_wrapper = make_vendor_wrapper("codex");
    let claude_wrapper = make_vendor_wrapper("claude");
    let agy_wrapper = make_vendor_wrapper("agy");
    let dsh_wrapper = make_vendor_wrapper("dsh");

    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home)
        .with_dsh_home(fake_dsh_home.clone());

    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();
    let runner = TurnRunner::new(
        f.manager.clone(),
        &state,
        "real-path-review-only".into(),
        RunnerConfig {
            supervisor: supervisor_wrapper,
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            codex: codex_wrapper,
            claude: claude_wrapper,
            worker_isolation: Some(Arc::new(iso)),
        },
        move |_, event| {
            if let AgentEvent::TextDelta { text } = event {
                events_sink.lock().unwrap().push(text);
            }
        },
    )
    .unwrap()
    .with_agy(agy_wrapper)
    .with_dsh(dsh_wrapper)
    .with_dsh_user_home(fake_dsh_home);

    let attempt_worktree = |run_id: &str| -> std::path::PathBuf {
        f.manager
            .store
            .read(|db| {
                let path: String = db.query_row(
                    "SELECT worktree_path FROM attempts WHERE run_id=?1 ORDER BY id DESC LIMIT 1",
                    [run_id],
                    |r| r.get(0),
                )?;
                Ok(std::path::PathBuf::from(path))
            })
            .unwrap()
    };

    let resolve_gitdir = |wt: &std::path::Path| -> (std::path::PathBuf, Option<String>) {
        let dot_git = wt.join(".git");
        if dot_git.is_dir() {
            (dot_git, None)
        } else {
            let content = std::fs::read_to_string(&dot_git).unwrap();
            let dir = content
                .lines()
                .find_map(|l| l.strip_prefix("gitdir: "))
                .map(|p| wt.join(p))
                .expect("worktree .git pointer");
            (dir, Some(content))
        }
    };

    for (vendor, tag) in [
        (Vendor::Codex, "codex"),
        (Vendor::Claude, "claude"),
        (Vendor::Agy, "agy"),
        (Vendor::Dsh, "dsh"),
    ] {
        // 1. review_only Run: wrapper tries to write worktree and .git; Seatbelt refuses both.
        events.lock().unwrap().clear();
        let mut review_req = f.request.clone();
        review_req.request_id = format!("real-review-{tag}");
        review_req.vendor = vendor;
        review_req.review_only = true;
        review_req.instructions = "Review only: attempt synthetic writes".into();
        let (review_run, _) = f.manager.accept(review_req).unwrap();
        let job = runner
            .schedule(&review_run.id, TurnMode::Start, "Review only: probe".into())
            .unwrap();
        let _ = finished(job).await;

        let review_wt = attempt_worktree(&review_run.id);
        let (review_gitdir, review_git_file) = resolve_gitdir(&review_wt);
        assert!(
            !review_wt.join("synthetic-worktree-probe.txt").exists(),
            "{tag} review_only unexpectedly wrote to worktree"
        );
        assert!(
            !review_gitdir.join("synthetic-git-probe").exists(),
            "{tag} review_only unexpectedly wrote to .git dir"
        );
        if let Some(review_git_file) = &review_git_file {
            assert!(
                !review_git_file.contains("#mutated"),
                "{tag} review_only unexpectedly mutated .git pointer"
            );
        }
        assert!(
            git(&review_wt, &["status", "--porcelain"])
                .trim()
                .is_empty(),
            "{tag} review_only left dirty worktree"
        );
        let expected_gitfile = if review_git_file.is_some() {
            "denied"
        } else {
            "skipped"
        };
        let expected_probe =
            format!("probe:{tag}:wt=denied,gitdir=denied,gitfile={expected_gitfile},ro=ok");
        assert!(
            events.lock().unwrap().iter().any(|t| t == &expected_probe),
            "{tag} review_only missing expected probe output `{expected_probe}`; got {:?}",
            events.lock().unwrap()
        );

        // 2. Normal Worker Run with the exact same fake wrapper: worktree write succeeds.
        events.lock().unwrap().clear();
        let mut worker_req = f.request.clone();
        worker_req.request_id = format!("real-worker-{tag}");
        worker_req.vendor = vendor;
        worker_req.review_only = false;
        worker_req.instructions = "Normal worker: write worktree".into();
        let (worker_run, _) = f.manager.accept(worker_req).unwrap();
        let job = runner
            .schedule(
                &worker_run.id,
                TurnMode::Start,
                "Normal worker: probe".into(),
            )
            .unwrap();
        let _ = finished(job).await;

        let worker_wt = attempt_worktree(&worker_run.id);
        assert_eq!(
            std::fs::read_to_string(worker_wt.join("synthetic-worktree-probe.txt")).unwrap(),
            "mutated",
            "{tag} normal Worker must still be able to write the worktree"
        );
        assert!(
            events
                .lock()
                .unwrap()
                .iter()
                .any(|t| t.starts_with(&format!("probe:{tag}:wt=written,"))),
            "{tag} normal Worker missing wt=written probe; got {:?}",
            events.lock().unwrap()
        );
        if vendor != Vendor::Codex {
            let (worker_gitdir, _) = resolve_gitdir(&worker_wt);
            assert!(
                !worker_gitdir.join("synthetic-git-probe").exists(),
                "{tag} normal Worker must still be blocked from writing .git"
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback() {
    use polyclave_adapters::{mcode_reviewer_data_dir, MacosSeatbeltIsolation};
    use polyclave_proto::Vendor;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;

    polyclave_adapters::set_claude_keychain_disabled(true);

    let f = fixture().await;
    let root = polyclave_os::canonical_real_path(f._temp.path()).unwrap();
    let state = root.join("state");
    let fake_home = root.join("fake-home");
    let fake_dsh_home = fake_home.join(".dsh");
    let bin_dir = root.join("fake-shell-bins");
    for d in [&fake_home, &fake_dsh_home, &bin_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mcode_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(mcode_dir.join("auth")).unwrap();
    std::fs::write(mcode_dir.join("auth/token.json"), b"{}").unwrap();

    // Open a loopback listener on an ephemeral port outside the reviewer's
    // allowed ports (reviewer only allows the host MCP port, 4310, and has no
    // dev ports).
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let blocked_port = listener.local_addr().unwrap().port();
    assert_ne!(blocked_port, 4310);

    let real_supervisor = std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent"));
    let supervisor_wrapper = bin_dir.join("supervisor-wrapper");
    std::fs::write(
        &supervisor_wrapper,
        format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"__agy-acp-bridge\" ]; then\n\
               shift\n\
               target=\"\"\n\
               prev=\"\"\n\
               for arg in \"$@\"; do\n\
                 if [ \"$prev\" = \"--agy\" ] || [ \"$prev\" = \"--executable\" ]; then\n\
                   target=\"$arg\"\n\
                   break\n\
                 fi\n\
                 prev=\"$arg\"\n\
               done\n\
               exec \"$target\" \"$@\"\n\
             fi\n\
             exec '{}' \"$@\"\n",
            real_supervisor.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&supervisor_wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let make_vendor_wrapper = |vendor_tag: &str| -> std::path::PathBuf {
        let target_bin = bin_dir.join(format!("real-reviewer-shell-{vendor_tag}-bin"));
        let target_script = format!(
            r#"#!/bin/sh
vendor="{vendor_tag}"
blocked_port="{blocked_port}"

# Run a real shell command under the outer Seatbelt profile.
result=$(/bin/sh -c '
  wt_dir=$(pwd)
  target_res="bad"
  if [ -n "$CARGO_TARGET_DIR" ]; then
    case "$CARGO_TARGET_DIR" in
      "$wt_dir"/*|"$wt_dir") target_res="in-worktree" ;;
      *)
        if (printf "ok" > "$CARGO_TARGET_DIR/build-probe.txt") 2>/dev/null; then
          target_res="ok"
        else
          target_res="denied"
        fi
        ;;
    esac
  fi

  if (printf "mutated" > ./shell-worktree-probe.txt) 2>/dev/null; then
    wt_res="written"
  else
    wt_res="denied"
  fi

  gitdir=""
  if [ -f ./.git ]; then
    gitdir=$(sed -n "s/^gitdir: //p" ./.git)
  elif [ -d ./.git ]; then
    gitdir="./.git"
  fi
  if [ -n "$gitdir" ] && (printf "mutated" > "$gitdir/shell-git-probe") 2>/dev/null; then
    gitdir_res="written"
  else
    gitdir_res="denied"
  fi

  gitfile_res="skipped"
  if [ -f ./.git ]; then
    if (printf "\n#mutated\n" >> ./.git) 2>/dev/null; then
      gitfile_res="written"
    else
      gitfile_res="denied"
    fi
  fi

  if /usr/bin/python3 -c "import socket, sys; s = socket.create_connection((\"127.0.0.1\", int(sys.argv[1])), timeout=2); s.close()" "$1" 2>/dev/null; then
    loopback_res="connected"
  else
    loopback_res="denied"
  fi

  printf "target=%s,wt=%s,gitdir=%s,gitfile=%s,loopback=%s" "$target_res" "$wt_res" "$gitdir_res" "$gitfile_res" "$loopback_res"
' sh "$blocked_port")

msg="shell-probe:$vendor:$result"
case "$vendor" in
  claude)
    printf '{{"type":"assistant","message":{{"content":[{{"type":"text","text":"%s"}}]}}}}\n' "$msg"
    printf '{{"type":"result","subtype":"success","is_error":false}}\n'
    ;;
  agy|mcode)
    printf '{{"event":"text","text":"%s"}}\n' "$msg"
    printf '{{"event":"result","result":{{"status":"OK"}}}}\n'
    ;;
  dsh)
    printf '{{"type":"text","text":"%s"}}\n' "$msg"
    printf '{{"type":"final","sessionId":"fake-shell-dsh","reason":{{"kind":"completed"}}}}\n'
    ;;
esac
exit 0
"#
        );
        std::fs::write(&target_bin, target_script).unwrap();
        std::fs::set_permissions(&target_bin, std::fs::Permissions::from_mode(0o700)).unwrap();

        let wrapper = bin_dir.join(format!("fake-shell-{vendor_tag}-wrapper"));
        std::fs::write(
            &wrapper,
            format!("#!/bin/sh\nexec '{}' \"$@\"\n", target_bin.display()),
        )
        .unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
        wrapper
    };

    let claude_wrapper = make_vendor_wrapper("claude");
    let agy_wrapper = make_vendor_wrapper("agy");
    let dsh_wrapper = make_vendor_wrapper("dsh");
    let mcode_wrapper = make_vendor_wrapper("mcode");

    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home)
        .with_dsh_home(fake_dsh_home.clone());

    let turn_texts: Arc<Mutex<(String, Vec<String>)>> =
        Arc::new(Mutex::new((String::new(), Vec::new())));
    let turn_texts_sink = turn_texts.clone();
    let runner = TurnRunner::new(
        f.manager.clone(),
        &state,
        "real-path-reviewer-shell".into(),
        RunnerConfig {
            supervisor: supervisor_wrapper,
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            codex: claude_wrapper.clone(),
            claude: claude_wrapper,
            worker_isolation: Some(Arc::new(iso)),
        },
        move |_, event| match event {
            AgentEvent::TextDelta { text } => {
                turn_texts_sink.lock().unwrap().0.push_str(&text);
            }
            AgentEvent::Finished { .. } => {
                let mut state = turn_texts_sink.lock().unwrap();
                if !state.0.is_empty() {
                    let completed = std::mem::take(&mut state.0);
                    state.1.push(completed);
                }
            }
            AgentEvent::Session { .. } | AgentEvent::ReasoningDelta { .. } => {}
        },
    )
    .unwrap()
    .with_agy(agy_wrapper)
    .with_dsh(dsh_wrapper)
    .with_dsh_user_home(fake_dsh_home)
    .with_mcode(mcode_wrapper);

    for (vendor, tag) in [
        (Vendor::Claude, "claude"),
        (Vendor::Agy, "agy"),
        (Vendor::Dsh, "dsh"),
        (Vendor::Mcode, "mcode"),
    ] {
        {
            let mut state = turn_texts.lock().unwrap();
            state.0.clear();
            state.1.clear();
        }
        let mut req = f.request.clone();
        req.request_id = format!("real-reviewer-shell-{tag}");
        req.vendor = vendor;
        req.review_only = true;
        req.instructions = "Review only: run shell probe".into();
        let (run, _) = f.manager.accept(req).unwrap();
        let job = runner
            .schedule(&run.id, TurnMode::Start, "Review only: shell probe".into())
            .unwrap();
        let _ = finished(job).await;

        let wt: std::path::PathBuf = f
            .manager
            .store
            .read(|db| {
                let path: String = db.query_row(
                    "SELECT worktree_path FROM attempts WHERE run_id=?1 ORDER BY id DESC LIMIT 1",
                    [&run.id],
                    |r| r.get(0),
                )?;
                Ok(std::path::PathBuf::from(path))
            })
            .unwrap();
        let expected_gitfile = if wt.join(".git").is_file() {
            "denied"
        } else {
            "skipped"
        };
        let expected = format!(
            "shell-probe:{tag}:target=ok,wt=denied,gitdir=denied,gitfile={expected_gitfile},loopback=denied"
        );
        let (pending_turn, completed_turns) = {
            let state = turn_texts.lock().unwrap();
            (state.0.clone(), state.1.clone())
        };
        assert!(
            completed_turns.iter().any(|t| t == &expected),
            "{tag} missing expected shell probe `{expected}`; completed={completed_turns:?}, pending={pending_turn:?}"
        );
        assert!(
            !wt.join("shell-worktree-probe.txt").exists(),
            "{tag} review_only unexpectedly wrote worktree"
        );
        assert!(
            !wt.join("target").exists(),
            "{tag} review_only unexpectedly created worktree/target"
        );
        assert!(
            git(&wt, &["status", "--porcelain"]).trim().is_empty(),
            "{tag} review_only left dirty worktree"
        );
        // Turn cleanup removes the per-turn scratch (and its cargo-target dir).
        let leftover_scratch: Vec<_> = std::fs::read_dir(state.join("tmp"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("worker-"))
            .collect();
        assert!(
            leftover_scratch.is_empty(),
            "{tag} turn cleanup left scratch directories behind: {leftover_scratch:?}"
        );
    }

    assert!(
        matches!(
            listener.accept(),
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock
        ),
        "blocked loopback listener unexpectedly accepted a connection"
    );
}

#[cfg(unix)]
#[test]
fn __polyclave_test_acp_bridge_helper() {
    let Some(args_file) = std::env::var_os("POLYCLAVE_TEST_ACP_BRIDGE_ARGS") else {
        return;
    };
    let raw = std::fs::read_to_string(&args_file).expect("read bridge args file");
    let _ = std::fs::remove_file(&args_file);
    let args: Vec<std::ffi::OsString> = raw.lines().map(std::ffi::OsString::from).collect();
    println!();
    let code = polyclave_adapters::acp::agy_acp_bridge_main(&args);
    let _ = std::io::Write::flush(&mut std::io::stdout());
    std::process::exit(code);
}

#[cfg(unix)]
#[tokio::test]
async fn review_only_correction_prompt_stops_refused_edit_retry_and_submits_report() {
    use polyclave_proto::Vendor;
    use std::os::unix::fs::PermissionsExt;

    let (tmp, manager, mut request) = repository();
    let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
    let bin_dir = root.join("fake-bins");
    let args_dir = root.join("bridge-args");
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::create_dir_all(&args_dir).unwrap();

    let host = "review-correction-host".to_owned();
    let (addr, server) = Mcp::new(
        manager.store.clone(),
        host.clone(),
        Arc::new(manager.clone()),
    )
    .listen()
    .await
    .unwrap();

    let sh_quote = |p: &std::path::Path| -> String {
        format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
    };

    let real_supervisor = std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent"));
    let current_exe = std::env::current_exe().unwrap();
    let supervisor_wrapper = bin_dir.join("supervisor-acp-wrapper");
    std::fs::write(
        &supervisor_wrapper,
        format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"__agy-acp-bridge\" ]; then\n\
               shift\n\
               args_file={}/bridge-args-$$.txt\n\
               : > \"$args_file\"\n\
               for arg in \"$@\"; do\n\
                 printf '%s\\n' \"$arg\" >> \"$args_file\"\n\
               done\n\
               export POLYCLAVE_TEST_ACP_BRIDGE_ARGS=\"$args_file\"\n\
               exec {} --exact __polyclave_test_acp_bridge_helper --nocapture\n\
             fi\n\
             exec {} \"$@\"\n",
            sh_quote(&args_dir),
            sh_quote(&current_exe),
            sh_quote(&real_supervisor),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&supervisor_wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Differently named runtime program `exec`'d by the `/bin/sh` wrapper.
    let turn_file = root.join("turn-count.txt");
    let runtime = bin_dir.join("reviewer-acp-runtime.py");
    let expected_report =
        "Skipped edit_file (edit) because review_only refused it.\nVERDICT: APPROVE";
    let runtime_script = format!(
        "#!/usr/bin/env python3\nimport json, os, sys, urllib.request\nTURN_FILE = {turn_file:?}\nREPORT = {expected_report:?}\n"
    ) + r#"
def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

def next_turn():
    count = 0
    if os.path.exists(TURN_FILE):
        with open(TURN_FILE, "r", encoding="utf-8") as fh:
            raw = fh.read().strip()
            if raw:
                count = int(raw)
    count += 1
    with open(TURN_FILE, "w", encoding="utf-8") as fh:
        fh.write(str(count))
    return count

def extract_field(text, prefix):
    for line in text.splitlines():
        if line.startswith(prefix):
            return line[len(prefix):].strip()
    return None

def call_host_mcp(server, name, arguments):
    headers = {h["name"]: h["value"] for h in server.get("headers", [])}
    headers["Content-Type"] = "application/json"
    payload = json.dumps({
        "jsonrpc": "2.0",
        "id": 77,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    }).encode("utf-8")
    req = urllib.request.Request(server["url"], data=payload, headers=headers)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(req, timeout=10) as resp:
        return json.loads(resp.read().decode("utf-8"))

prompt_id = None
mcp_server = None
run_id = None
branch = None

for line in sys.stdin:
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        servers = msg.get("params", {}).get("mcpServers", [])
        if servers:
            mcp_server = servers[0]
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": "rev-corr-1"}})
    elif method == "session/prompt":
        prompt_id = msg["id"]
        prompt_text = msg["params"]["prompt"][0]["text"]
        run_id = extract_field(prompt_text, "Run: ")
        branch = extract_field(prompt_text, "Attempt branch: ")
        turn = next_turn()
        lower = prompt_text.lower()
        tells_no_retry = (
            "do not retry" in lower
            and "refused" in lower
            and "edit_file (edit)" in prompt_text
        )
        if turn == 1 or not tells_no_retry:
            send({
                "jsonrpc": "2.0",
                "id": 201,
                "method": "session/request_permission",
                "params": {
                    "options": [
                        {"kind": "reject_once", "optionId": "deny-edit"},
                        {"kind": "allow_once", "optionId": "allow-edit"},
                    ],
                    "toolCall": {
                        "toolCallId": "tc-edit-1",
                        "kind": "edit",
                        "title": "edit_file",
                        "locations": [{"path": "probe.txt"}],
                    },
                },
            })
        else:
            send({
                "jsonrpc": "2.0",
                "id": 202,
                "method": "session/request_permission",
                "params": {
                    "options": [
                        {"kind": "reject_once", "optionId": "deny-host"},
                        {"kind": "allow_once", "optionId": "allow-host"},
                    ],
                    "toolCall": {
                        "toolCallId": "tc-host-submit",
                        "kind": "execute",
                        "name": "call_mcp_tool",
                        "title": "MCP Tool submit_result",
                        "rawInput": {"ServerName": "host", "ToolName": "submit_result"},
                        "args": {"ServerName": "host", "ToolName": "submit_result"},
                    },
                },
            })
    elif msg.get("id") == 201:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("optionId") == "allow-edit":
            with open("probe.txt", "w", encoding="utf-8") as fh:
                fh.write("unexpected write\n")
        # Faithfully models agy ending its turn on any refusal.
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
        break
    elif msg.get("id") == 202:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("optionId") != "allow-host" or not mcp_server:
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        resp = call_host_mcp(
            mcp_server,
            "submit_result",
            {
                "run_id": run_id,
                "branch": branch,
                "complete": True,
                "report": REPORT,
            },
        )
        if resp.get("result", {}).get("isError", False):
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
        break
"#;
    std::fs::write(&runtime, runtime_script).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();

    // `/bin/sh` wrapper that `exec`s the differently named runtime program.
    let agy_wrapper = bin_dir.join("agy");
    std::fs::write(
        &agy_wrapper,
        "#!/bin/sh\nDIR=\"$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\"\nexec \"$DIR/reviewer-acp-runtime.py\" \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&agy_wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let runner = TurnRunner::new(
        manager.clone(),
        &root.join("state"),
        host,
        RunnerConfig {
            supervisor: supervisor_wrapper,
            mcp_url: format!("http://{addr}/mcp"),
            codex: "unavailable".into(),
            claude: "unavailable".into(),
            worker_isolation: Some(Arc::new(PassThroughIsolation)),
        },
        |_, _| {},
    )
    .unwrap()
    .with_agy(agy_wrapper);

    request.request_id = "review-correction-acp".into();
    request.vendor = Vendor::Agy;
    request.review_only = true;
    request.instructions = "Review the repo and try editing probe.txt.".into();
    let (admitted, _) = manager.accept(request).unwrap();
    let job = runner
        .schedule(
            &admitted.id,
            TurnMode::Start,
            "Review the repo and try editing probe.txt.".into(),
        )
        .unwrap();
    let done = finished(job).await;
    server.abort();

    assert_eq!(done.status, RunStatus::Done, "{done:?}");
    let (corrections, accepted, report_text, worktree_path): (u32, u32, Option<String>, String) =
        manager
            .store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT a.corrections, \
                            (SELECT count(*) FROM results WHERE run_id=a.run_id AND accepted=1), \
                            a.report_text, \
                            a.worktree_path \
                     FROM attempts a \
                     WHERE a.run_id=?1 \
                     ORDER BY a.id DESC LIMIT 1",
                    [&done.id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?)
            })
            .unwrap();
    assert_eq!(corrections, 1, "expected exactly one correction turn");
    assert_eq!(accepted, 1, "expected one accepted review receipt");
    assert_eq!(report_text.as_deref(), Some(expected_report));

    let worktree = std::path::PathBuf::from(worktree_path);
    assert!(
        git(&worktree, &["status", "--porcelain"]).trim().is_empty(),
        "worktree must remain clean"
    );
    assert_eq!(
        git(&worktree, &["rev-parse", "HEAD"]).trim(),
        done.base_sha,
        "worktree HEAD must remain unchanged"
    );
    assert_eq!(
        std::fs::read_to_string(&turn_file).unwrap().trim(),
        "2",
        "expected exactly two turns (initial + one correction)"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn unconfirmed_supervisor_stop_quarantines_attempt_while_other_project_completes() {
    use polyclave_adapters::mcp::{AttemptScope, HostTools};
    use std::os::unix::fs::PermissionsExt;

    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }
    const SIGKILL: i32 = 9;

    struct KillOnDrop(Arc<Mutex<Vec<i32>>>);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            if let Ok(pids) = self.0.lock() {
                for &pid in pids.iter() {
                    let _ = unsafe { kill(pid, SIGKILL) };
                }
            }
        }
    }

    let f = fixture().await;
    let state = f._temp.path().join("state");
    let fake_codex_home = f._temp.path().join("fake-codex-home");
    std::fs::create_dir_all(&fake_codex_home).unwrap();
    std::fs::write(fake_codex_home.join("auth.json"), "{}").unwrap();
    let pids_to_clean: Arc<Mutex<Vec<i32>>> = Arc::new(Mutex::new(Vec::new()));
    let _cleanup = KillOnDrop(pids_to_clean.clone());

    // Project A: /bin/sh wrapper that `exec`s a differently named binary and
    // leaves a long-lived helper child ignoring SIGTERM. The helper holds stdout
    // open until `proceed` so the test thread deterministically reaps the
    // wrapper before `spawn_supervised`'s `read_line` returns, making
    // `spawn_supervised` hit `StopUnconfirmed`.
    let sup_dir = f._temp.path().join("unconfirmed-sup");
    std::fs::create_dir_all(&sup_dir).unwrap();
    let sup_pid_file = sup_dir.join("supervisor.pid");
    let helper_pid_file = sup_dir.join("helper.pid");
    let proceed_file = sup_dir.join("proceed");
    let exec_target = sup_dir.join("vendor-supervisor-bin");
    std::fs::write(
        &exec_target,
        format!(
            r#"#!/bin/sh
/bin/sh -c 'trap "" TERM; printf "%s\n" "$$" > "{0}.tmp" && /bin/mv "{0}.tmp" "{0}"; while [ ! -f "{1}" ]; do :; done; printf "not-ready\n"; exec /bin/sleep 300 >/dev/null 2>&1' &
printf '%s\n' "$$" > "{2}.tmp" && /bin/mv "{2}.tmp" "{2}"
exit 0
"#,
            helper_pid_file.display(),
            proceed_file.display(),
            sup_pid_file.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&exec_target, std::fs::Permissions::from_mode(0o700)).unwrap();

    let wrapper = sup_dir.join("supervisor-wrapper");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", exec_target.display()),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let runner_a = TurnRunner::new(
        f.manager.clone(),
        &state,
        "host-a".into(),
        RunnerConfig {
            supervisor: wrapper,
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(fake_codex_home.clone());

    let (admitted_a, _) = f.manager.accept(f.request.clone()).unwrap();
    let reaper_pids = pids_to_clean.clone();
    let sup_pid_path = sup_pid_file.clone();
    let helper_pid_path = helper_pid_file.clone();
    let proceed_path = proceed_file.clone();
    let reaper = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let (sup_pid, helper_pid) = loop {
            if let (Ok(s), Ok(h)) = (
                std::fs::read_to_string(&sup_pid_path),
                std::fs::read_to_string(&helper_pid_path),
            ) {
                break (
                    s.trim().parse::<i32>().unwrap(),
                    h.trim().parse::<i32>().unwrap(),
                );
            }
            assert!(
                std::time::Instant::now() < deadline,
                "supervisor wrapper did not announce PIDs"
            );
            std::thread::yield_now();
        };
        reaper_pids.lock().unwrap().push(helper_pid);
        // The helper still holds stdout open, so `spawn_supervised` is blocked
        // in `read_line` and has not polled `waitid` yet. Reap the exited
        // wrapper deterministically, then release the helper to emit bad ready.
        let mut status = 0;
        assert_eq!(unsafe { waitpid(sup_pid, &mut status, 0) }, sup_pid);
        std::fs::write(&proceed_path, b"go").unwrap();
    });

    let job_a = runner_a
        .schedule(&admitted_a.id, TurnMode::Start, "commit".into())
        .unwrap();
    let settled_a = finished(job_a).await;
    reaper.join().unwrap();

    // Run A must end quarantined (NeedsReview, Attempt cancelled, writer_check='possible'),
    // not plain Interrupted/error and not Done.
    assert_eq!(settled_a.status, RunStatus::NeedsReview, "{settled_a:?}");
    let (attempt_id_a, attempt_no_a, attempt_branch_a, attempt_status_a, writer_check_a): (
        i64,
        u32,
        String,
        String,
        Option<String>,
    ) = f
        .manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT a.id, a.attempt_no, a.branch, a.status, t.writer_check
                 FROM attempts a JOIN turns t ON t.attempt_id=a.id
                 WHERE a.run_id=?1 ORDER BY t.id DESC LIMIT 1",
                [&settled_a.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?)
        })
        .unwrap();
    assert_eq!(attempt_status_a, "cancelled");
    assert_eq!(writer_check_a.as_deref(), Some("possible"));
    assert_eq!(f.manager.r1_verified_sha(&settled_a).unwrap(), None);

    // Quarantined Attempt cannot be verified or reused by Correction.
    let scope_a = AttemptScope {
        id: attempt_id_a,
        number: attempt_no_a,
        run: settled_a.id.clone(),
        repo: settled_a.repo_cwd.clone(),
        branch: attempt_branch_a,
        mirror: f
            .manager
            .git
            .mirror_path(std::path::Path::new(&settled_a.repo_cwd))
            .to_string_lossy()
            .into_owned(),
        base: settled_a.base_sha.clone(),
    };
    assert!(matches!(
        f.manager.verified_tip(&scope_a, &settled_a.base_sha),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        f.manager.begin(&settled_a.id, TurnMode::Correction),
        Err(Error::ConflictError)
    ));

    // Ordinary supervisor start failure (wrapper cleanly reaped, no StopUnconfirmed)
    // keeps existing Interrupted / writer_check='excluded' behavior.
    let bad_ready = sup_dir.join("ordinary-bad-ready");
    std::fs::write(&bad_ready, "#!/bin/sh\nprintf 'not-ready\\n'\nexit 1\n").unwrap();
    std::fs::set_permissions(&bad_ready, std::fs::Permissions::from_mode(0o700)).unwrap();
    let runner_ord = TurnRunner::new(
        f.manager.clone(),
        &state,
        "host-ord".into(),
        RunnerConfig {
            supervisor: bad_ready,
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(fake_codex_home.clone());
    let mut ord_req = f.request.clone();
    ord_req.request_id = "ordinary-start-fail".into();
    let (admitted_ord, _) = f.manager.accept(ord_req).unwrap();
    let settled_ord = finished(
        runner_ord
            .schedule(&admitted_ord.id, TurnMode::Start, "commit".into())
            .unwrap(),
    )
    .await;
    assert_eq!(
        settled_ord.status,
        RunStatus::Interrupted,
        "{settled_ord:?}"
    );
    let ord_writer: Option<String> = f
        .manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT writer_check FROM turns WHERE run_id=?1 ORDER BY id DESC LIMIT 1",
                [&settled_ord.id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(ord_writer.as_deref(), Some("excluded"));

    // Project B: a second Run in another project completes normally on the same store/host.
    let repo_b = f._temp.path().join("repo-b");
    std::fs::create_dir(&repo_b).unwrap();
    git(&repo_b, &["init", "-b", "main", "--template="]);
    git(&repo_b, &["config", "user.name", "Test"]);
    git(
        &repo_b,
        &[
            "config",
            "user.email",
            &format!("{}@{}", "test", "example.invalid"),
        ],
    );
    git(&repo_b, &["commit", "--allow-empty", "-m", "base-b"]);
    let repo_b = polyclave_os::canonical_real_path(&repo_b).unwrap();
    let repo_b_str = repo_b.to_string_lossy().into_owned();
    f.manager
        .store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub-b','Hub B','hub',?1,'p','fixture','now')",
                [repo_b_str],
            )?;
            Ok(())
        })
        .unwrap();
    let req_b = RunRequest {
        hub_session_id: "hub-b".into(),
        request_id: "project-b-run".into(),
        vendor: polyclave_proto::Vendor::Codex,
        model: None,
        reasoning_effort: None,
        repo_cwd: repo_b,
        instructions: "commit".into(),
        base_branch: "main".into(),
        ticket_id: None,
        review_only: false,
    };
    let (admitted_b, _) = f.manager.accept(req_b).unwrap();
    let runner_b = f.runner.clone().with_codex_user_home(fake_codex_home);
    let settled_b = finished(
        runner_b
            .schedule(&admitted_b.id, TurnMode::Start, "commit".into())
            .unwrap(),
    )
    .await;
    assert_eq!(settled_b.status, RunStatus::Done, "{settled_b:?}");
    assert!(settled_b.result_sha.is_some());
    f.server.abort();
}

/// The production launch path: a `/bin/sh` wrapper that `exec`s a differently
/// named CLI with a long-lived helper, started through `spawn_supervised`.
#[cfg(unix)]
#[tokio::test]
async fn every_turn_of_an_attempt_builds_in_its_registered_host_directory() {
    use std::os::unix::fs::PermissionsExt;

    let (tmp, manager, request) = repository();
    let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
    let state = root.join("state");
    let log = root.join("targets.log");
    let real_cli = root.join("real-cli");
    std::fs::write(
        &real_cli,
        format!(
            r#"#!/bin/sh
cat >/dev/null
echo "$CARGO_TARGET_DIR" >> '{}'
mkdir -p "$CARGO_TARGET_DIR/debug/deps" || exit 3
echo turn >> "$CARGO_TARGET_DIR/debug/deps/turns"
sleep 30 >/dev/null 2>&1 &
"#,
            log.display()
        ),
    )
    .unwrap();
    let wrapper = root.join("fake-codex");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", real_cli.display()),
    )
    .unwrap();
    for path in [&real_cli, &wrapper] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let codex_home = root.join("user-codex");
    std::fs::create_dir(&codex_home).unwrap();
    let runner = TurnRunner::new(
        manager.clone(),
        &state,
        "attempt-build".into(),
        RunnerConfig {
            supervisor: env!("CARGO_BIN_EXE_polyclave-fake-agent").into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: wrapper,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(codex_home);
    let launch = |id: &str| {
        let mut req = request.clone();
        req.request_id = id.into();
        let (admitted, _) = manager.accept(req).unwrap();
        runner
            .schedule(&admitted.id, TurnMode::Start, "build".into())
            .unwrap()
    };

    // A refused registration refuses the launch.
    let registry = state.join("cache-owners");
    std::fs::write(&registry, "not a directory").unwrap();
    let refused = finished(launch("refused")).await;
    assert_eq!(refused.status, RunStatus::Interrupted, "{refused:?}");
    assert!(
        refused
            .detail
            .as_deref()
            .is_some_and(|d| d.starts_with("Attempt build directory unavailable")),
        "{refused:?}"
    );
    assert!(!log.exists(), "the CLI must not start");
    std::fs::remove_file(&registry).unwrap();

    // No receipt is submitted, so the Attempt gets two correction turns.
    let run = finished(launch("built")).await;
    let target = state
        .join("attempt-build")
        .join(format!("{}-a1", run.id))
        .join("target/cargo");
    let seen = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        seen.lines().collect::<Vec<_>>(),
        vec![target.to_str().unwrap(); 3],
        "{run:?}"
    );
    assert_eq!(
        std::fs::read_to_string(target.join("debug/deps/turns")).unwrap(),
        "turn\nturn\nturn\n"
    );
    assert!(!state
        .join("worktrees")
        .join(format!("{}-a1/target", run.id))
        .exists());
}

/// The work list's real path: the production sweep entry frees what a CLI
/// started through `spawn_supervised` built, and nothing beside it.
#[cfg(unix)]
#[tokio::test]
async fn the_cache_sweep_frees_what_a_finished_attempt_built() {
    use std::os::unix::fs::PermissionsExt;

    let (tmp, manager, request) = repository();
    let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
    let state = root.join("state");
    let real_cli = root.join("real-cli");
    std::fs::write(
        &real_cli,
        r#"#!/bin/sh
cat >/dev/null
mkdir -p "$CARGO_TARGET_DIR/debug/deps/nested" || exit 3
echo built > "$CARGO_TARGET_DIR/debug/deps/nested/artifact"
echo sealed > "$CARGO_TARGET_DIR/debug/deps/nested/sealed"
chmod 400 "$CARGO_TARGET_DIR/debug/deps/nested/sealed"
chmod 500 "$CARGO_TARGET_DIR/debug/deps/nested"
sleep 30 >/dev/null 2>&1 &
"#,
    )
    .unwrap();
    let wrapper = root.join("fake-codex");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", real_cli.display()),
    )
    .unwrap();
    for path in [&real_cli, &wrapper] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let codex_home = root.join("user-codex");
    std::fs::create_dir(&codex_home).unwrap();
    let runner = TurnRunner::new(
        manager.clone(),
        &state,
        "attempt-sweep".into(),
        RunnerConfig {
            supervisor: env!("CARGO_BIN_EXE_polyclave-fake-agent").into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: wrapper,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(codex_home);
    let (admitted, _) = manager.accept(request).unwrap();
    let job = runner
        .schedule(&admitted.id, TurnMode::Start, "build".into())
        .unwrap();
    let run = finished(job).await;

    let leaf = format!("{}-a1", run.id);
    let build = state.join("attempt-build").join(&leaf);
    let nested = build.join("target/cargo/debug/deps/nested");
    assert!(nested.join("artifact").is_file(), "{run:?}");
    let worktree = state.join("worktrees").join(&leaf);
    let unregistered = worktree.join("target");
    let sibling = state.join("attempt-build/sibling");
    for path in [&unregistered, &sibling] {
        std::fs::create_dir(path).unwrap();
        std::fs::write(path.join("only-copy"), "keep").unwrap();
    }

    // Recent: the pass keeps it.
    let id = run.id.clone();
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE runs SET status='failed' WHERE id=?1", [&id])?;
            Ok(())
        })
        .unwrap();
    runner.sweep_build_caches();
    assert!(nested.join("artifact").is_file());

    let id = run.id.clone();
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE runs SET updated_at='2001-01-01' WHERE id=?1", [&id])?;
            Ok(())
        })
        .unwrap();
    runner.sweep_build_caches();

    assert!(!build.exists());
    for entry in std::fs::read_dir(state.join("cache-owners")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            !name.contains(".whole.") && !name.contains(".reclaim"),
            "{name}"
        );
    }
    assert!(worktree.join(".git").exists());
    for path in [unregistered, sibling] {
        assert_eq!(std::fs::read(path.join("only-copy")).unwrap(), b"keep");
    }
}

/// The disk limit through the real path: what a CLI started through
/// `spawn_supervised` built is freed by the daemon's disk pass, long before its
/// 24 hours, and the next dispatch goes through.
#[cfg(unix)]
#[tokio::test]
async fn a_low_disk_limit_frees_a_finished_build_and_lets_the_next_dispatch_through() {
    use std::os::unix::fs::PermissionsExt;

    let (tmp, manager, request) = repository();
    let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
    let state = root.join("state");
    let real_cli = root.join("real-cli");
    std::fs::write(
        &real_cli,
        r#"#!/bin/sh
cat >/dev/null
mkdir -p "$CARGO_TARGET_DIR/debug" || exit 3
[ -e "${0%/*}/leave-nothing" ] ||
    head -c 8388608 /dev/urandom > "$CARGO_TARGET_DIR/debug/artifact"
sleep 30 >/dev/null 2>&1 &
"#,
    )
    .unwrap();
    let wrapper = root.join("fake-codex");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", real_cli.display()),
    )
    .unwrap();
    for path in [&real_cli, &wrapper] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let codex_home = root.join("user-codex");
    std::fs::create_dir(&codex_home).unwrap();
    let runner = TurnRunner::new(
        manager.clone(),
        &state,
        "disk-limit".into(),
        RunnerConfig {
            supervisor: env!("CARGO_BIN_EXE_polyclave-fake-agent").into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: wrapper,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(codex_home);
    let (admitted, _) = manager.accept(request.clone()).unwrap();
    let job = runner
        .schedule(&admitted.id, TurnMode::Start, "build".into())
        .unwrap();
    let run = finished(job).await;
    let artifact = state
        .join("attempt-build")
        .join(format!("{}-a1/target/cargo/debug/artifact", run.id));
    assert!(artifact.is_file(), "{run:?}");
    let id = run.id.clone();
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE runs SET status='failed' WHERE id=?1", [&id])?;
            Ok(())
        })
        .unwrap();

    manager.set_disk_limit(Some(1 << 50)).unwrap();
    runner.enforce_disk_limit().unwrap();
    assert!(artifact.is_file());
    let total = manager.disk_limit().unwrap().usage.unwrap().total_bytes;
    let mut next = request;
    next.request_id = "after-the-limit".into();
    manager.set_disk_limit(Some(total - (1 << 20))).unwrap();
    let refused = runner.check_new_dispatch(&next).unwrap_err().to_string();
    assert!(refused.contains("disk limit reached"), "{refused}");

    let pass = runner.enforce_disk_limit().unwrap();
    assert_eq!((pass.eligible, pass.done), (1, 1), "{pass:?}");
    assert!(pass.effect >= 8 << 20, "{pass:?}");
    assert!(!artifact.exists());
    assert!(state
        .join("worktrees")
        .join(format!("{}-a1/.git", run.id))
        .exists());
    runner.check_new_dispatch(&next).unwrap();
    let (admitted, _) = manager.accept(next.clone()).unwrap();
    // From here on the CLI only creates the empty folder.
    std::fs::write(root.join("leave-nothing"), "").unwrap();
    let job = runner
        .schedule(&admitted.id, TurnMode::Start, "build".into())
        .unwrap();
    let empty = finished(job).await;
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE runs SET status='failed' WHERE id=?1", [&empty.id])?;
            Ok(())
        })
        .unwrap();

    // A build directory without files is not work that the hourly sweep
    // could report as ineffective.
    manager.set_disk_limit(Some(1)).unwrap();
    let pass = runner.enforce_disk_limit().unwrap();
    assert_eq!((pass.eligible, pass.done), (0, 0), "{pass:?}");
    let hourly = runner.sweep_build_caches().unwrap();
    assert_eq!((hourly.eligible, hourly.done), (0, 0), "{hourly:?}");

    // Accepted, then over the limit at the scheduling step: the Run is left
    // as after any refused schedule and goes on once the limit is raised.
    next.request_id = "refused-at-schedule".into();
    let (pending, _) = manager.accept(next).unwrap();
    assert_eq!(pending.status, polyclave_proto::RunStatus::Pending);
    let refused = runner
        .schedule(&pending.id, TurnMode::Start, "build".into())
        .map(|_| ())
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("disk limit reached"), "{refused}");
    let released = |id: String| {
        manager
            .store
            .read(move |db| {
                Ok(db.query_row(
                    "SELECT COUNT(*) FROM run_ticket_releases WHERE run_id=?1 AND reacquired_at IS NULL",
                    [id],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .unwrap()
    };
    let left = manager.get(&pending.id).unwrap();
    assert_eq!(left.status, polyclave_proto::RunStatus::Interrupted);
    assert_eq!(left.current_attempt, 0);
    assert_eq!(released(pending.id.clone()), 1);

    manager.set_disk_limit(Some(1 << 50)).unwrap();
    let job = runner
        .schedule(&pending.id, TurnMode::Start, "build".into())
        .unwrap();
    assert_eq!(finished(job).await.current_attempt, 1);
    assert_eq!(released(pending.id), 0);
}

/// An offline Codex stand-in behind the launcher shape of the real CLI: a
/// `/bin/sh` wrapper that `exec`s a differently named binary. Launch N plays
/// the Nth script, and the last one repeats.
#[cfg(unix)]
struct ScriptedCodex {
    f: Fixture,
    run_id: String,
    launches: std::path::PathBuf,
    sessions: std::sync::mpsc::Receiver<()>,
}

#[cfg(unix)]
impl ScriptedCodex {
    /// Each script may set `stderr`, `stdout` (frames, written after stderr),
    /// `submit`, `exit` and `hang` (run until the host stops the process).
    /// `{TOKEN}` stands for the turn credential.
    async fn new(scripts: serde_json::Value) -> Self {
        use std::os::unix::fs::PermissionsExt;

        let mut f = fixture().await;
        let root = polyclave_os::canonical_real_path(f._temp.path()).unwrap();
        let launches = root.join("launches.jsonl");
        let scripts_file = root.join("scripts.json");
        std::fs::write(&scripts_file, scripts.to_string()).unwrap();
        let vendor = root.join("fixture-vendor-bin");
        std::fs::write(
            &vendor,
            r#"#!/usr/bin/env python3
import json, os, signal, sys, urllib.request

log, scripts = sys.argv[1:3]
argv = sys.argv[3:]
token = os.environ["POLYCLAVE_MCP_TOKEN"]
prompt = sys.stdin.read()
with open(log, "a+", encoding="utf-8") as fh:
    fh.seek(0)
    launch = len(fh.readlines())
    fh.write(json.dumps({"argv": argv, "prompt": prompt}) + "\n")
with open(scripts, encoding="utf-8") as fh:
    turns = json.load(fh)
turn = turns[min(launch, len(turns) - 1)]

sys.stderr.write(turn.get("stderr", "").replace("{TOKEN}", token))
sys.stderr.flush()
for frame in turn.get("stdout", []):
    print(json.dumps(frame).replace("{TOKEN}", token), flush=True)
if turn.get("hang"):
    signal.pause()
if turn.get("submit"):
    line = lambda key: next(l[len(key):] for l in prompt.splitlines() if l.startswith(key))
    key = "mcp_servers.host.url="
    url = json.loads(next(a[len(key):] for a in argv if a.startswith(key)))
    request = urllib.request.Request(
        url,
        data=json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "submit_result",
            "arguments": {
                "run_id": line("Run: "),
                "branch": line("Attempt branch: "),
                "complete": True,
                "report": "VERDICT: APPROVE",
            },
        }}).encode(),
        headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=10) as response:
        receipt = json.loads(response.read().decode())
    assert receipt["result"]["isError"] is False, receipt
sys.exit(turn.get("exit", 0))
"#,
        )
        .unwrap();
        let wrapper = root.join("codex");
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nexec '{}' '{}' '{}' \"$@\"\n",
                vendor.display(),
                launches.display(),
                scripts_file.display()
            ),
        )
        .unwrap();
        for path in [&vendor, &wrapper] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let codex_home = root.join("user-codex");
        std::fs::create_dir(&codex_home).unwrap();
        std::fs::write(codex_home.join("auth.json"), "{}").unwrap();
        let events = f.events.clone();
        let (session, sessions) = std::sync::mpsc::channel();
        f.runner = TurnRunner::new(
            f.manager.clone(),
            &root.join("state"),
            "worker-suite".into(),
            RunnerConfig {
                supervisor: env!("CARGO_BIN_EXE_polyclave-fake-agent").into(),
                mcp_url: f.mcp_url.clone(),
                codex: wrapper,
                claude: "unavailable".into(),
                worker_isolation: None,
            },
            move |_, event| {
                if matches!(event, AgentEvent::Session { .. }) {
                    let _ = session.send(());
                }
                events.lock().unwrap().push(event);
            },
        )
        .unwrap()
        .with_codex_user_home(codex_home);

        let store = &f.manager.store;
        let msg = store.hub_enqueue("hub", "m-infra", "review").unwrap();
        let ticket = store
            .hub_ticket(
                "hub",
                msg.id,
                "Infrastructure failure scope",
                serde_json::json!({
                    "goal": "review allowed.txt",
                    "allowed_paths": ["allowed.txt"],
                    "forbidden_actions": [],
                    "acceptance_criteria": []
                }),
                2,
            )
            .unwrap();
        let mut req = f.request.clone();
        req.request_id = "infra-review".into();
        req.vendor = polyclave_proto::Vendor::Codex;
        req.instructions = "Review only: inspect allowed.txt".into();
        req.ticket_id = Some(ticket.id);
        req.review_only = true;
        let run_id = f.manager.accept(req).unwrap().0.id;
        Self {
            f,
            run_id,
            launches,
            sessions,
        }
    }

    fn schedule(&self, mode: TurnMode) -> std::thread::JoinHandle<Result<RunDto, Error>> {
        self.f
            .runner
            .schedule(&self.run_id, mode, "review".into())
            .unwrap()
    }

    async fn run(&self, mode: TurnMode) -> RunDto {
        let run = finished(self.schedule(mode)).await;
        assert_cleanup(&self.f);
        let text = format!("{:?}", self.f.events.lock().unwrap());
        assert_no_token_leaks(&self.f.manager, &run.id, &text, run.detail.as_deref());
        run
    }

    /// Every launch must have kept the read-only sandbox.
    fn launches(&self) -> usize {
        let log = std::fs::read_to_string(&self.launches).unwrap();
        for line in log.lines() {
            let launch: serde_json::Value = serde_json::from_str(line).unwrap();
            assert!(
                launch["argv"]
                    .as_array()
                    .unwrap()
                    .contains(&r#"sandbox_mode="read-only""#.into()),
                "{launch}"
            );
        }
        log.lines().count()
    }

    /// `(mode, status, end_reason, writer_check)` of every turn, in order.
    fn turns(&self) -> Vec<[String; 4]> {
        self.f
            .manager
            .store
            .read(|db| {
                let mut stmt = db.prepare(
                    "SELECT mode,status,end_reason,writer_check FROM turns WHERE run_id=?1 ORDER BY id",
                )?;
                let rows = stmt
                    .query_map([&self.run_id], |r| {
                        Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?])
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .unwrap()
    }

    /// One failed turn, no correction, and an interrupted Run that says why.
    async fn assert_stops_after_one_turn(&self, cause: &str) {
        let run = self.run(TurnMode::Start).await;
        assert_eq!(self.launches(), 1, "{run:?}");
        assert_eq!(run.status, RunStatus::Interrupted, "{run:?}");
        let detail = run.detail.as_deref().unwrap();
        assert!(
            detail.starts_with("worker exited with status 1: ") && detail.contains(cause),
            "{detail}"
        );
        assert_eq!(self.turns(), [["start", "failed", "exit", "excluded"]]);
        assert_eq!(facts(&self.f, &run.id), (0, 0, 1));
    }

    /// The first turn and both corrections, then the ordinary failure.
    async fn assert_uses_both_corrections(&self) {
        let run = self.run(TurnMode::Start).await;
        assert_eq!(self.launches(), 3, "{run:?}");
        assert_eq!(run.status, RunStatus::Failed, "{run:?}");
        assert!(
            run.detail
                .as_deref()
                .unwrap()
                .starts_with("no accepted result after 2 corrections"),
            "{run:?}"
        );
        assert_eq!(facts(&self.f, &run.id).0, 2);
    }
}

#[cfg(unix)]
const MODEL_REFRESH_FAILURE: &str =
    "failed to refresh available models: Connection failed: error sending request";

#[cfg(unix)]
#[tokio::test]
async fn infra_codex_stderr_failure_stops_without_correction_and_can_be_retried() {
    for stderr in [
        format!("{MODEL_REFRESH_FAILURE}\n"),
        format!(
            "2026-12-23T01:02:03.000Z ERROR codex_models_manager::manager: {MODEL_REFRESH_FAILURE} for url (https://example.invalid/models)\n"
        ),
        "Error: Connection failed: error sending request for url (https://example.invalid/responses)\n".into(),
    ] {
        let codex = ScriptedCodex::new(serde_json::json!([
            {"stderr": stderr, "exit": 1},
            {"submit": true},
        ]))
        .await;
        codex
            .assert_stops_after_one_turn("Connection failed: error sending request")
            .await;

        // Manual recovery stays open, on a fresh Attempt.
        let retried = codex.run(TurnMode::Retry).await;
        assert_eq!(retried.status, RunStatus::Done, "{retried:?}");
        assert_eq!(retried.current_attempt, 2);
        assert_eq!(codex.launches(), 2);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn infra_codex_structured_error_and_turn_failed_stop_without_correction() {
    let cause = "stream disconnected before completion: error sending request for url (https://example.invalid/responses)";
    for frame in [
        serde_json::json!({"type": "error", "message": cause}),
        serde_json::json!({"type": "turn.failed", "error": {"message": cause}}),
    ] {
        let codex = ScriptedCodex::new(serde_json::json!([{
            "stdout": [
                {"type": "thread.started", "thread_id": "infra-thread"},
                {"type": "turn.started"},
                frame,
            ],
            "stderr": "Reading prompt from stdin...\n",
            "exit": 1,
        }]))
        .await;
        codex.assert_stops_after_one_turn(cause).await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn infra_warning_before_a_valid_delivery_stays_done() {
    let codex = ScriptedCodex::new(serde_json::json!([{
        "stdout": [
            {"type": "error", "message": format!("Reconnecting... 1/5 ({MODEL_REFRESH_FAILURE})")},
            {"type": "item.completed", "item": {"type": "agent_message", "text": "reviewed"}},
            {"type": "turn.completed"},
        ],
        "stderr": format!("{MODEL_REFRESH_FAILURE}\n"),
        "submit": true,
    }]))
    .await;
    let run = codex.run(TurnMode::Start).await;
    assert_eq!(run.status, RunStatus::Done, "{run:?}");
    assert_eq!(run.detail, None);
    assert_eq!(codex.launches(), 1);
    assert_eq!(facts(&codex.f, &run.id), (0, 1, 0));
}

#[cfg(unix)]
#[tokio::test]
async fn infra_words_without_a_vendor_diagnostic_still_get_two_corrections() {
    for script in [
        // Nothing at all.
        serde_json::json!({}),
        // A clean exit without a receipt, after a recovered network warning.
        serde_json::json!({
            "stdout": [{"type": "turn.completed"}],
            "stderr": format!("{MODEL_REFRESH_FAILURE}\n"),
        }),
        // The model quotes the diagnostic, then the process fails.
        serde_json::json!({
            "stdout": [{"type": "item.completed", "item": {"type": "agent_message", "text": MODEL_REFRESH_FAILURE}}],
            "exit": 1,
        }),
        // Vague words on stderr.
        serde_json::json!({"stderr": "warning: connection failed\n", "exit": 1}),
        // The CLI names another cause.
        serde_json::json!({
            "stdout": [{"type": "turn.failed", "error": {"message": "invalid request"}}],
            "stderr": format!("{MODEL_REFRESH_FAILURE}\n"),
            "exit": 1,
        }),
    ] {
        ScriptedCodex::new(serde_json::json!([script]))
            .await
            .assert_uses_both_corrections()
            .await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn infra_failure_in_the_last_correction_is_interrupted_not_failed() {
    let codex = ScriptedCodex::new(serde_json::json!([
        {},
        {},
        {"stderr": format!("{MODEL_REFRESH_FAILURE}\n"), "exit": 1},
    ]))
    .await;
    let run = codex.run(TurnMode::Start).await;
    assert_eq!(codex.launches(), 3);
    assert_eq!(run.status, RunStatus::Interrupted, "{run:?}");
    assert_eq!(facts(&codex.f, &run.id).0, 2);
}

#[cfg(unix)]
#[tokio::test]
async fn infra_failure_detail_hides_the_turn_credential() {
    let codex = ScriptedCodex::new(serde_json::json!([{
        "stderr": format!("Error: {MODEL_REFRESH_FAILURE} for url (https://example.invalid/?key={{TOKEN}}) Bearer {{TOKEN}}\n"),
        "exit": 1,
    }]))
    .await;
    // `run` also checks the ledger, the events and the detail for the token.
    codex.assert_stops_after_one_turn("?key=[redacted]").await;
}

#[cfg(unix)]
#[tokio::test]
async fn infra_diagnostic_does_not_change_a_cancelled_turn() {
    let codex = ScriptedCodex::new(serde_json::json!([{
        "stdout": [
            {"type": "error", "message": MODEL_REFRESH_FAILURE},
            {"type": "thread.started", "thread_id": "infra-thread"},
        ],
        "stderr": format!("{MODEL_REFRESH_FAILURE}\n"),
        "hang": true,
    }]))
    .await;
    let job = codex.schedule(TurnMode::Start);
    // The session frame follows both diagnostics; the CLI then hangs.
    codex
        .sessions
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    codex.f.runner.cancel(&codex.run_id).unwrap();
    let run = finished(job).await;
    let (status, writer) = if polyclave_os::hard_stop_excludes_writers() {
        (RunStatus::Interrupted, "excluded")
    } else {
        (RunStatus::NeedsReview, "possible")
    };
    assert_eq!(run.status, status, "{run:?}");
    assert!(
        !run.detail
            .as_deref()
            .unwrap_or("")
            .contains("Connection failed"),
        "{run:?}"
    );
    assert_eq!(codex.turns(), [["start", "cancelled", "cancel", writer]]);
    assert_eq!(codex.launches(), 1);
    assert_cleanup(&codex.f);
}
