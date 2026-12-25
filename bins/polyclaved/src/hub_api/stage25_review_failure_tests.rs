//! S25-15: why and where a gate review failed, and what the gate stores of it.
//! The gates run through the real pipeline and `HostReviewerExecutor`. The model
//! is a scripted fake or an offline fake CLI, never a vendor or a network call.
//!
//! Sensitive fixtures are assembled at run time, so that nobody who reviews
//! this file has to quote one.
use super::tests::*;
use super::*;
use polyclave_adapters::acp::{AcpAgent, PermissionPolicy};
use polyclave_hub::{ReviewErrorClass as Class, ReviewStage as Stage};
use polyclave_proto::{PrGateKind, PrGateStatus, ScmPolicy};
use std::os::unix::fs::PermissionsExt;
use tower::ServiceExt;

const MODEL: &str = "MiniMax-M4";

fn token() -> String {
    let prefix: String = ['g', 'h', 'p', '_'].iter().collect();
    format!("{prefix}fixture")
}

fn host_path() -> String {
    ["/", "Us", "ers", "/", "someone", "/checkout/lib.rs"].concat()
}

/// Untrusted text that also names other classes. None of it may be stored, and
/// none of it may select a class.
fn secret() -> String {
    format!(
        "{} {} canary-detail timed out, HTTP 401, quota",
        token(),
        host_path()
    )
}

#[track_caller]
fn assert_redacted(text: &str) {
    for private in [token(), host_path(), "canary-detail".into()] {
        assert!(!text.contains(&private), "private content in {text}");
    }
}

type Step = (Vec<ProviderEvent>, HubResult<String>);

/// Replays one step per call: its events, then its reply or error.
struct Script {
    steps: Mutex<std::collections::VecDeque<Step>>,
    calls: std::sync::atomic::AtomicUsize,
}

impl Script {
    fn new(steps: Vec<Step>) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps.into()),
            calls: Default::default(),
        })
    }
}

impl HubModelProvider for Script {
    fn complete(
        &self,
        _: HubRequest,
        events: broadcast::Sender<ProviderEvent>,
    ) -> ProviderFuture<'_> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let step = self.steps.lock().unwrap().pop_front();
        Box::pin(async move {
            let (sent, reply) = step.expect("no provider call beyond the budget");
            for event in sent {
                let _ = events.send(event);
            }
            Ok(HubReply {
                text: reply?,
                ..Default::default()
            })
        })
    }
}

fn text() -> ProviderEvent {
    ProviderEvent::Text(secret())
}

fn reasoning() -> ProviderEvent {
    ProviderEvent::Reasoning(secret())
}

fn tool() -> ProviderEvent {
    ProviderEvent::ToolDelta {
        index: 0,
        arguments: secret(),
    }
}

fn review(verdict: &str, comments: &str, files: &[&str]) -> Step {
    let reply = json!({"verdict": verdict, "comments": comments, "files": files});
    (Vec::new(), Ok(reply.to_string()))
}

fn approve() -> Step {
    review("approve", COMPLETE_TEST_REVIEW_REPORT, &["src/lib.rs"])
}

fn uncovered() -> Step {
    review("approve", COMPLETE_TEST_REVIEW_REPORT, &[])
}

fn unreadable() -> Step {
    (Vec::new(), Ok(secret()))
}

fn unsafe_report() -> Step {
    let report =
        COMPLETE_TEST_REVIEW_REPORT.replace("## Safety", &format!("{}\n## Safety", token()));
    review("approve", &report, &["src/lib.rs"])
}

fn error(error: Error) -> Step {
    (vec![text()], Err(error))
}

fn http(status: u16) -> Error {
    Error::Http {
        status,
        detail: secret(),
    }
}

fn failed(class: Class, exit_code: Option<i32>) -> Error {
    Error::ReviewFailed {
        class,
        stage: Stage::Unknown,
        exit_code,
    }
}

struct Ran {
    gate: PrGateDto,
    category: Value,
    /// The `review_failure:` records, in stored order.
    records: Vec<Value>,
}

impl Ran {
    #[track_caller]
    fn assert_attempts(&self, expected: &[(u64, &str, &str)]) {
        let found: Vec<_> = self
            .records
            .iter()
            .map(|r| {
                (
                    r["attempt"].as_u64().unwrap(),
                    r["error_class"].as_str().unwrap(),
                    r["stage"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(found, expected, "{:?}", self.gate);
    }
}

/// A blind panel of two mcode seats. The first approves, the second fails.
async fn run_panel(hub: &Hub, state: &FsPath, kind: PrGateKind, policy: ScmPolicy) -> Ran {
    let home = polyclave_adapters::mcode_reviewer_data_dir(state).unwrap();
    std::fs::write(home.join("auth.json"), "{}").unwrap();
    set_one_shot_isolation_for_tests(state, Some(Arc::new(PassThroughOneShotIsolation)));
    let seat = |model: &str| RolePresetDto {
        role: AgentRole::CouncilSeat,
        vendor: Vendor::Mcode,
        model: Some(model.into()),
        reasoning_effort: Some(ReasoningEffort::High),
        updated_at: String::new(),
    };
    let seats = vec![seat("MiniMax-M4-first"), seat(MODEL)];
    hub.store
        .set_review_policy(ReviewMode::TokenSaverBlind, seats, 1, policy)
        .unwrap();
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    let pusher = Arc::new(MockPusher::new());
    hub.set_pusher(pusher.clone());

    let gate_id = match kind {
        PrGateKind::PerRun => {
            let (run, _, _) = setup_git_run_fixture(state, hub);
            let uri = format!("/api/pr-gates/{run}/run");
            let response = daemon_router(hub)
                .oneshot(authed_post(&uri, json!({})))
                .await
                .unwrap();
            assert!(response.status().is_success(), "{}", response.status());
            hub.store.list_pr_gates().unwrap()[0].id.clone()
        }
        PrGateKind::JobBranch => {
            let branch = "lead/failure";
            let (_, _, run, ..) = setup_two_run_job_branch_fixture(state, hub, branch);
            let Ok((request, ..)) = hub.prepare_pr_gate_run(PrGateRunInputs {
                kind: Some(kind),
                target_id: run,
                resume_gate_id: None,
                ticket_id: None,
                repo_cwd: None,
                hub_session_id: None,
                repo_slug: None,
                branch: Some(branch.into()),
                job_branch: Some(branch.into()),
                head_sha: None,
                pr_title: None,
                pr_body: None,
                is_high_risk: None,
                reviewers: None,
                review_mode: None,
                work_list: None,
            }) else {
                panic!("the job branch must be admissible");
            };
            let (gate, _) = admit_pr_gate(&hub.store, &request).unwrap();
            hub.recover_job_branch_gates().await;
            gate.id
        }
    };
    hub.wait_pr_gate(&gate_id).await;
    let gate = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(gate.kind, kind);
    assert_eq!(gate.status, PrGateStatus::Escalated, "{gate:?}");
    assert!(pusher.pushed.lock().unwrap().is_empty());

    let receipt = hub.store.pr_gate_failure_receipt(&gate_id).unwrap();
    let receipt = json!(receipt.expect("an escalation stores a receipt"));
    let sessions: Vec<String> = hub
        .store
        .read(|db| {
            let mut query = db.prepare("SELECT id FROM sessions WHERE role='hub'")?;
            let ids = query.query_map([], |r| r.get(0))?;
            Ok(ids.collect::<Result<_, _>>()?)
        })
        .unwrap();
    let mut notices = String::new();
    for id in sessions {
        notices.push_str(&format!("{:?}", hub.store.hub_messages(&id).unwrap()));
    }
    assert!(notices.contains(gate.status_detail.as_deref().unwrap()));
    for stored in [&receipt.to_string(), &format!("{gate:?}"), &notices] {
        assert_redacted(stored);
    }
    let records = receipt["evidence_refs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r.as_str()?.strip_prefix("review_failure:"))
        .map(|json| serde_json::from_str(json).unwrap())
        .collect();
    Ran {
        gate,
        category: receipt["category"].clone(),
        records,
    }
}

async fn scripted(kind: PrGateKind, policy: ScmPolicy, second_seat: Vec<Step>) -> Ran {
    let (dir, hub, _rx) = test_hub().await;
    let calls = second_seat.len() + 1;
    let mut steps: Vec<Step> = std::iter::once(approve()).chain(second_seat).collect();
    if kind == PrGateKind::JobBranch {
        // The files that the two Runs of its fixture change.
        for reply in steps.iter_mut().filter_map(|(_, r)| r.as_mut().ok()) {
            *reply = reply.replace(r#"["src/lib.rs"]"#, r#"["src/one.rs","src/two.rs"]"#);
        }
    }
    let model = Script::new(steps);
    REVIEW_PROVIDER_OVERRIDES
        .lock()
        .unwrap()
        .push((dir.path().to_path_buf(), model.clone()));
    hub.set_reviewer(Arc::new(HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        // Only resolved by the preflight, never started.
        cli_overrides: vec![(Vendor::Mcode, std::env::current_exe().unwrap())],
    }));
    let ran = run_panel(&hub, dir.path(), kind, policy).await;
    assert_eq!(model.calls.load(Ordering::SeqCst), calls);
    hub.close().await;
    ran
}

async fn local(steps: Vec<Step>) -> Ran {
    scripted(PrGateKind::PerRun, ScmPolicy::LocalOnly, steps).await
}

#[track_caller]
fn assert_full_record(ran: &Ran, class: &str) {
    ran.assert_attempts(&[(1, class, "model_wait")]);
    let record = &ran.records[0];
    for (key, value) in [
        ("gate_id", json!(ran.gate.id)),
        ("seat_index", json!(1)),
        ("vendor", json!("mcode")),
        ("model", json!(MODEL)),
        ("reasoning_effort", json!("high")),
        ("chunk_index", json!(1)),
        ("chunk_count", json!(1)),
        ("timeout_ms", json!(600_000)),
        ("deadline_source", json!("existing_one_shot_timeout")),
    ] {
        assert_eq!(record[key], value, "{key}");
    }
    let elapsed = record["elapsed_ms"].as_u64().unwrap();
    assert!(record["last_activity_ms"].as_u64().unwrap() <= elapsed);
    let class = Class::ALL.iter().find(|c| c.as_str() == class).unwrap();
    let summary = polyclave_hub::pr_gate::ReviewFailure::summary(*class);
    assert_eq!(record["summary"], summary);
    assert_eq!(ran.category, "review_blocked");
    assert_eq!(
        ran.gate.status_detail.as_deref().unwrap(),
        format!(
            "Review call failed: {} at stage model_wait (seat 1, reviewer mcode {MODEL}, chunk 1 of 1, attempt 1)",
            class.as_str()
        )
    );
}

#[tokio::test]
async fn each_provider_failure_escalates_a_per_run_gate_with_its_class() {
    let stalled = Error::TurnStalled {
        quiet: Duration::from_secs(2),
        limit: Duration::from_secs(1),
    };
    for (class, failure) in [
        ("timeout", stalled),
        ("transport", Error::Transport),
        ("authentication", http(401)),
        ("quota", http(402)),
        ("rate_limit", http(429)),
        ("permission", http(403)),
        ("protocol", Error::Protocol),
        ("cancelled", Error::Cancelled),
        ("process_exit", failed(Class::ProcessExit, Some(3))),
        ("unknown", failed(Class::Unknown, None)),
    ] {
        let ran = local(vec![error(failure)]).await;
        assert_full_record(&ran, class);
        let code = (class == "process_exit").then_some(3);
        assert_eq!(ran.records[0]["exit_code"], json!(code));
    }
}

#[tokio::test]
async fn a_job_branch_gate_stores_the_same_record() {
    let step = error(http(429));
    let ran = scripted(PrGateKind::JobBranch, ScmPolicy::LocalOnly, vec![step]).await;
    assert_full_record(&ran, "rate_limit");
    let ran = scripted(
        PrGateKind::JobBranch,
        ScmPolicy::LocalOnly,
        vec![unreadable(), uncovered()],
    )
    .await;
    ran.assert_attempts(&[(1, "parse", "parse"), (2, "parse", "validation")]);
}

#[tokio::test]
async fn both_attempts_are_kept_and_the_old_details_are_unchanged() {
    let coverage = format!("Coverage verification failed for chunk 1 (reviewer mcode {MODEL})");
    let parse = format!("Reviewer mcode ({MODEL}) reply could not be parsed after retry (chunk 1)");
    let ran = local(vec![unreadable(), uncovered()]).await;
    ran.assert_attempts(&[(1, "parse", "parse"), (2, "parse", "validation")]);
    assert_eq!(ran.gate.status_detail.as_ref(), Some(&coverage));

    let ran = local(vec![uncovered(), unreadable()]).await;
    ran.assert_attempts(&[(1, "parse", "validation"), (2, "parse", "parse")]);
    assert_eq!(ran.gate.status_detail.as_ref(), Some(&parse));

    // A provider error ends the review on either attempt.
    let ran = local(vec![unreadable(), error(http(504))]).await;
    ran.assert_attempts(&[(1, "parse", "parse"), (2, "timeout", "model_wait")]);
    let detail = ran.gate.status_detail.as_deref().unwrap();
    assert!(detail.contains("timeout") && detail.contains("attempt 2"));
}

#[tokio::test]
async fn verdict_and_publication_refusals_keep_their_detail_and_gain_evidence() {
    let conflict = COMPLETE_TEST_REVIEW_REPORT.replace("APPROVE", "REQUEST CHANGES");
    let ran = local(vec![review("approve", &conflict, &["src/lib.rs"])]).await;
    ran.assert_attempts(&[(1, "parse", "validation")]);
    assert_eq!(ran.records[0]["seat_index"], 1);
    assert_eq!(
        ran.gate.status_detail.as_deref(),
        Some("Reviewer report rejected (chunk 1): structured verdict disagrees with the final VERDICT line")
    );

    // The correction call itself failed, so its class is not the refusal's.
    for (second, class, stage) in [
        (error(http(504)), "timeout", "model_wait"),
        (unsafe_report(), "parse", "validation"),
    ] {
        let ran = scripted(
            PrGateKind::PerRun,
            ScmPolicy::SingleAccount,
            vec![unsafe_report(), second],
        )
        .await;
        ran.assert_attempts(&[(1, "parse", "validation"), (2, class, stage)]);
        assert_eq!(
            ran.gate.status_detail.as_deref(),
            Some("review withheld: check source, length and private content")
        );
    }
}

fn chunk(vendor: Vendor) -> ReviewWorktreeRequest {
    ReviewWorktreeRequest {
        chunk_index: 2,
        chunk_count: 3,
        chunk_files: vec!["src/lib.rs".into()],
        chunk_text: secret(),
        range_overview: String::new(),
        reasoning_effort: None,
        cross_review_summary: None,
        gate_id: "gate".into(),
        repo_slug: "org/repo".into(),
        pr_number: 0,
        base_sha: "base".into(),
        head_sha: "head".into(),
        worktree_path: PathBuf::new(),
        vendor,
        model: MODEL.into(),
        work_list: None,
    }
}

async fn chunk_failure(
    path: ReviewPath,
    steps: Vec<Step>,
) -> polyclave_hub::pr_gate::ReviewFailureDiagnostic {
    let provider = Script::new(steps);
    let request = chunk(Vendor::Claude);
    let error = execute_review_chunk_with_mandate(provider.as_ref(), path, request, None, true)
        .await
        .unwrap_err();
    assert_redacted(&format!("{error} {error:?}"));
    let Error::ReviewFailure(failure) = error else {
        panic!("{error:?}");
    };
    assert_eq!((failure.last.chunk_index, failure.last.chunk_count), (2, 3));
    failure.last
}

#[tokio::test]
async fn the_stage_is_the_last_one_observed_and_never_invented() {
    use ReviewPath::{Acp, Api, Cli};
    let silent = Vec::new;
    let flood = || (0..200).map(|_| text()).chain([tool()]).collect();
    for (path, events, failure, stage, active) in [
        (Cli, silent(), Error::Transport, Stage::CliLaunch, false),
        (Acp, silent(), Error::Transport, Stage::AcpHandshake, false),
        // The API client does not say how far a failed request came...
        (Api, silent(), Error::Transport, Stage::Unknown, false),
        // ...but a status answers a request that was sent.
        (Api, silent(), http(401), Stage::PromptSend, false),
        (Cli, vec![text()], Error::Transport, Stage::ModelWait, true),
        // Reasoning shows the stage. It is not activity.
        (Acp, vec![reasoning()], http(500), Stage::ModelWait, false),
        (Api, vec![text(), tool()], http(500), Stage::ToolWait, true),
        // More events than the channel holds: the newest still count.
        (Cli, flood(), Error::Transport, Stage::ToolWait, true),
        (
            Cli,
            vec![text(), ProviderEvent::Finished],
            Error::Protocol,
            Stage::FinalOutput,
            true,
        ),
        (Acp, silent(), Error::NotStarted, Stage::CliLaunch, false),
    ] {
        let last = chunk_failure(path, vec![(events, Err(failure))]).await;
        assert_eq!(last.stage, stage);
        assert_eq!(last.last_activity_ms.is_some(), active, "{stage:?}");
        let (limit, source) = match path {
            Api => (None, "api_client"),
            _ => (Some(600_000), "existing_one_shot_timeout"),
        };
        assert_eq!((last.timeout_ms, last.deadline_source), (limit, source));
    }
    // The host refused the second launch. A first one keeps its own error.
    let refused = || (Vec::new(), Err(Error::Refused(secret())));
    let last = chunk_failure(ReviewPath::Acp, vec![unreadable(), refused()]).await;
    assert_eq!((last.stage, last.attempt), (Stage::Unknown, 2));
    assert_eq!(last.error_class, Class::Unknown);
    let provider = Script::new(vec![refused()]);
    let request = chunk(Vendor::Mcode);
    let first =
        execute_review_chunk_with_mandate(provider.as_ref(), Acp, request, None, true).await;
    assert!(matches!(first, Err(Error::Refused(_))));
    let last = chunk_failure(ReviewPath::Cli, vec![unreadable(), unreadable()]).await;
    assert_eq!((last.stage, last.attempt), (Stage::Parse, 2));
    let last = chunk_failure(ReviewPath::Cli, vec![uncovered(), uncovered()]).await;
    assert_eq!((last.stage, last.attempt), (Stage::Validation, 2));
}

fn executable(path: &FsPath, script: &str) {
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

/// A one-shot CLI whose private text goes to stdout and stderr before `body`.
fn fake_cli(root: &FsPath, vendor: Vendor, body: &str) -> OneShotCliModelProvider {
    let (work, home) = (root.join("work"), root.join("homes").join("one"));
    std::fs::create_dir(&work).unwrap();
    std::fs::create_dir(root.join("homes")).unwrap();
    polyclave_os::create_private_dir(&home).unwrap();
    let cli = root.join("cli");
    let secret = secret();
    executable(
        &cli,
        &format!("#!/bin/sh\ncat > /dev/null\necho '{secret}'\necho '{secret}' >&2\n{body}\n"),
    );
    OneShotCliModelProvider {
        vendor,
        executable: cli,
        state: root.to_path_buf(),
        isolated_home: home,
        workdir: work,
        seat_repo: None,
        store: None,
        repo_cwd: None,
        dsh_user_patch_override: Some(None),
    }
}

fn request() -> HubRequest {
    HubRequest {
        model: "default".into(),
        reasoning_effort: None,
        messages: vec![ChatMessage::text(Role::User, "review")],
        tools: Vec::new(),
    }
}

#[tokio::test]
async fn a_one_shot_cli_reports_what_the_host_saw_to_a_gate_review_only() {
    let (short, long) = (Duration::from_secs(1), Duration::from_secs(30));
    let failed_turn = r#"echo '{"type":"turn.failed"}'"#;
    for (vendor, body, limit, expected) in [
        (
            Vendor::Codex,
            "exec sleep 60",
            short,
            (Class::Timeout, Stage::ModelWait, None),
        ),
        (
            Vendor::Codex,
            "exit 7",
            long,
            (Class::ProcessExit, Stage::Unknown, Some(7)),
        ),
        (
            Vendor::Codex,
            failed_turn,
            long,
            (Class::Unknown, Stage::FinalOutput, None),
        ),
        // The deadline passed before the CLI was started.
        (
            Vendor::Codex,
            "exit 0",
            Duration::ZERO,
            (Class::Timeout, Stage::CliLaunch, None),
        ),
    ] {
        let run = |policy| {
            let root = tempfile::tempdir().unwrap();
            let cli = fake_cli(root.path(), vendor, body);
            async move {
                let (events, _) = broadcast::channel(8);
                let reply = cli
                    .complete_with_policy(request(), events, limit, policy)
                    .await;
                drop(root);
                reply.unwrap_err()
            }
        };
        let (review, other) = tokio::join!(
            run(PermissionPolicy::Reviewer),
            run(PermissionPolicy::DenyAll)
        );
        assert_redacted(&format!("{review} {review:?}"));
        let Error::ReviewFailed {
            class,
            stage,
            exit_code,
        } = review
        else {
            panic!("{vendor:?} {body:?}: {review:?}");
        };
        assert_eq!((class, stage, exit_code), expected);
        // Council seats keep the error they had.
        assert!(matches!(other, Error::Transport), "{other:?}");
    }
}

/// The executor below the vendor setup, with its own cancel channel.
fn direct(
    cli: &OneShotCliModelProvider,
    events: broadcast::Sender<ProviderEvent>,
) -> (one_shot::Review, polyclave_os::SpawnSpec) {
    let review = one_shot::Review {
        vendor: cli.vendor,
        prompt: "review".into(),
        events,
        scratch: one_shot::Scratch::create(&cli.isolated_home).unwrap(),
        overlay: None,
        store: None,
        repo_cwd: None,
    };
    let spec = polyclave_os::SpawnSpec {
        supervisor: one_shot::supervisor().unwrap(),
        worker: cli.executable.clone(),
        args: Vec::new(),
        cwd: cli.workdir.clone(),
        env: polyclave_adapters::base_environment(),
        released: review.scratch.0.join("released"),
    };
    (review, spec)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_and_an_incomplete_one_shot_have_their_own_class() {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let root = tempfile::tempdir().unwrap();
    let ready =
        r#"echo '{"type":"item.completed","item":{"type":"agent_message","text":"ready"}}'"#;
    let body = format!("{ready}\nexec sleep 60");
    let cli = fake_cli(root.path(), Vendor::Codex, &body);
    let (events, mut seen) = broadcast::channel(8);
    let (review, spec) = direct(&cli, events);
    let (stop, cancelled) = std::sync::mpsc::channel();
    let running = spawn_blocking(move || review.execute(&spec, deadline, &cancelled));
    let first = tokio::time::timeout(Duration::from_secs(10), seen.recv()).await;
    assert!(matches!(first, Ok(Ok(ProviderEvent::Text(_)))));
    stop.send(()).unwrap();
    let error = running.await.unwrap().unwrap_err();
    assert_eq!(error.review_class(), Class::Cancelled, "{error:?}");

    // DSH exited cleanly, but never sent its final event.
    let root = tempfile::tempdir().unwrap();
    let cli = fake_cli(root.path(), Vendor::Dsh, "exit 0");
    let (review, spec) = direct(&cli, broadcast::channel(8).0);
    let (_stop, cancelled) = std::sync::mpsc::channel();
    let running = spawn_blocking(move || review.execute(&spec, deadline, &cancelled));
    let error = running.await.unwrap().unwrap_err();
    assert_eq!(error.review_class(), Class::Protocol, "{error:?}");
}

/// An ACP agent that runs `action` when it receives `method`.
fn acp_agent(path: &FsPath, method: &str, action: &str) {
    let secret = secret();
    let script = format!(
        r#"#!/usr/bin/env python3
import json, os, sys, time
SECRET = {secret:?}
def send(m):
    print(json.dumps({{"jsonrpc": "2.0", **m}}), flush=True)
sys.stderr.write(SECRET)
mode = {{"configOptions": [{{"id": "permissionMode", "currentValue": "default"}}]}}
for line in sys.stdin:
    m = json.loads(line)
    if m.get("method") == "{method}":
        {action}
    elif "id" in m:
        send({{"id": m["id"], "result": {{"protocolVersion": 1, "sessionId": "s-1", **mode}}}})
"#
    );
    executable(path, &script);
}

const EXIT: &str = "os._exit(5)";
const HANG: &str = "time.sleep(60)";
const REFUSE: &str = r#"send({"id": m["id"], "error": {"code": -32000, "message": SECRET}})"#;
const STOP: &str = r#"send({"id": m["id"], "result": {"stopReason": SECRET}})"#;
const NO_REASON: &str = r#"send({"id": m["id"], "result": {}})"#;

#[tokio::test]
async fn an_acp_one_shot_names_the_step_that_failed_and_trusts_no_agent_text() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path();
    set_one_shot_isolation_for_tests(state, Some(Arc::new(PassThroughOneShotIsolation)));
    let home = polyclave_adapters::mcode_reviewer_data_dir(state).unwrap();
    std::fs::write(home.join("auth.json"), "{}").unwrap();
    let work = state.join("work");
    std::fs::create_dir(&work).unwrap();
    let run = |name: &str, method: &str, action: &str, policy| {
        let executable = state.join(name);
        acp_agent(&executable, method, action);
        let timeout = if action == HANG { 2 } else { 30 };
        run_mcode_one_shot(AcpOneShotRequest {
            agent: AcpAgent::Mcode,
            executable,
            state_dir: state.to_path_buf(),
            isolated_home: home.clone(),
            workdir: work.clone(),
            model: MODEL.into(),
            reasoning_effort: None,
            prompt: "review".into(),
            permission_policy: policy,
            events: broadcast::channel(8).0,
            timeout: Duration::from_secs(timeout),
        })
    };
    for (index, (method, action, class, stage)) in [
        ("initialize", HANG, Class::Timeout, Stage::AcpHandshake),
        ("initialize", EXIT, Class::ProcessExit, Stage::AcpHandshake),
        (
            "session/new",
            EXIT,
            Class::ProcessExit,
            Stage::SessionCreate,
        ),
        ("session/new", REFUSE, Class::Unknown, Stage::SessionCreate),
        (
            "session/set_config_option",
            EXIT,
            Class::ProcessExit,
            Stage::SessionCreate,
        ),
        ("session/prompt", HANG, Class::Timeout, Stage::ModelWait),
        ("session/prompt", REFUSE, Class::Unknown, Stage::ModelWait),
        ("session/prompt", STOP, Class::Unknown, Stage::FinalOutput),
        (
            "session/prompt",
            NO_REASON,
            Class::Protocol,
            Stage::FinalOutput,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let error = run(
            &format!("agent-{index}"),
            method,
            action,
            PermissionPolicy::Reviewer,
        )
        .await
        .unwrap_err();
        assert_redacted(&format!("{error} {error:?}"));
        let Error::ReviewFailed {
            class: got_class,
            stage: got_stage,
            ..
        } = error
        else {
            panic!("{method} {action}: {error:?}");
        };
        assert_eq!((got_class, got_stage), (class, stage), "{method} {action}");
    }
    let other = run(
        "agent-council",
        "initialize",
        EXIT,
        PermissionPolicy::DenyAll,
    )
    .await;
    assert!(matches!(other, Err(Error::Transport)), "{other:?}");
}

#[test]
fn only_exact_host_phrases_classify_a_bridge_failure() {
    for (text, class, stage) in [
        ("agy acp cancelled", Class::Cancelled, Stage::SessionCreate),
        (
            "agy acp closed its input",
            Class::Transport,
            Stage::SessionCreate,
        ),
        (
            "agy acp timed out before start",
            Class::Timeout,
            Stage::CliLaunch,
        ),
        ("could not start agy acp", Class::Unknown, Stage::CliLaunch),
        ("agy stopped: cancelled", Class::Unknown, Stage::FinalOutput),
        (
            "session/prompt: agy acp cancelled",
            Class::Unknown,
            Stage::ModelWait,
        ),
        (
            "agy acp timed out during something else",
            Class::Unknown,
            Stage::SessionCreate,
        ),
        ("mcode acp cancelled", Class::Unknown, Stage::SessionCreate),
        ("", Class::Unknown, Stage::SessionCreate),
    ] {
        let error = classify_bridge_error("agy", text, Stage::SessionCreate);
        let Error::ReviewFailed {
            class: got_class,
            stage: got_stage,
            ..
        } = error
        else {
            panic!("{error:?}");
        };
        assert_eq!((got_class, got_stage), (class, stage), "{text}");
    }
}

#[tokio::test]
async fn a_real_agent_process_that_dies_leaves_only_the_redacted_record() {
    let (dir, hub, _rx) = test_hub().await;
    let agent = dir.path().join("fake-mcode");
    // Both seats use this agent; the first call already ends the gate.
    acp_agent(&agent, "session/prompt", EXIT);
    hub.set_reviewer(Arc::new(HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Mcode, agent)],
    }));
    let ran = run_panel(&hub, dir.path(), PrGateKind::PerRun, ScmPolicy::LocalOnly).await;
    ran.assert_attempts(&[(1, "process_exit", "model_wait")]);
    assert_eq!(ran.records[0]["seat_index"], 0);
    assert_eq!(ran.records[0]["last_activity_ms"], Value::Null);
    hub.close().await;
}
