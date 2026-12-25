//! Publication safety of gate reviews, through the real gate and
//! `HostReviewerExecutor::run_review`. Only the model is a fake: it replays
//! replies, records each request and is never a vendor CLI or a network call.
//!
//! Sensitive fixtures are assembled at run time, so that nobody who reviews
//! this file has to quote one.
use super::tests::{
    authed_post, daemon_router, git_cmd, setup_git_run_fixture, test_hub, MockPusher,
    MockScmClient, MockScmState,
};
use super::*;
use polyclave_hub::pr_gate::run_pr_gate;
use polyclave_proto::{PrGateKind, PrGateStatus, ReviewVerdict, ScmPolicy};
use tower::ServiceExt;

const REFUSED: &str = "review withheld: check source, length and private content";
const FINDING: &str = "The prefix check ignores letter case";

fn token() -> String {
    let prefix: String = ['g', 'h', 'p', '_'].iter().collect();
    format!("{prefix}fixture")
}

fn host_path() -> String {
    ["/", "Us", "ers", "/", "someone", "/checkout/lib.rs"].concat()
}

/// A complete report with one finding, cited as `src/lib.rs:1`.
fn report(evidence: &str, conclusion: &str) -> String {
    format!(
        "## Callers\n`v` has no callers (src/lib.rs:1).\n\n## Safety constraints\n- {FINDING}, src/lib.rs:1: {evidence}\n\n## Frequency claims\nOnce per call.\n\nVERDICT: {conclusion}"
    )
}

fn reply(verdict: &str, comments: &str) -> Option<String> {
    reply_with_files(verdict, comments, &["src/lib.rs"])
}

fn reply_with_files(verdict: &str, comments: &str, files: &[&str]) -> Option<String> {
    Some(json!({"verdict": verdict, "comments": comments, "files": files}).to_string())
}

/// Replays one reply per call; `None` is a provider error.
struct FakeModel {
    replies: Mutex<std::collections::VecDeque<Option<String>>>,
    requests: Mutex<Vec<(String, String)>>,
}

impl HubModelProvider for FakeModel {
    fn complete(
        &self,
        request: HubRequest,
        _: broadcast::Sender<ProviderEvent>,
    ) -> ProviderFuture<'_> {
        let mut texts = request.messages.into_iter().map(|m| m.content);
        self.requests.lock().unwrap().push((
            texts.next().unwrap_or_default(),
            texts.next().unwrap_or_default(),
        ));
        let reply = self.replies.lock().unwrap().pop_front().flatten();
        Box::pin(async move {
            Ok(HubReply {
                text: reply.ok_or(Error::Transport)?,
                ..Default::default()
            })
        })
    }
}

/// The production reviewer, with `replies` as its model for this state directory.
fn host_reviewer(
    store: &Store,
    state: &FsPath,
    replies: Vec<Option<String>>,
) -> (HostReviewerExecutor, Arc<FakeModel>) {
    let model = Arc::new(FakeModel {
        replies: Mutex::new(replies.into()),
        requests: Mutex::default(),
    });
    REVIEW_PROVIDER_OVERRIDES
        .lock()
        .unwrap()
        .push((state.to_path_buf(), model.clone()));
    let host = HostReviewerExecutor {
        store: store.clone(),
        state: state.to_path_buf(),
        // Only resolved by the availability check, never started.
        cli_overrides: vec![(Vendor::Claude, std::env::current_exe().unwrap())],
    };
    (host, model)
}

fn reviewer_spec() -> ReviewerSpec {
    ReviewerSpec {
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
        reasoning_effort: None,
    }
}

struct GateRun {
    gate: PrGateDto,
    model: Arc<FakeModel>,
    pusher: Arc<MockPusher>,
    scm: Arc<MockScmState>,
    /// Everything the gate left in its record and in the Hub's messages.
    recorded: String,
}

impl GateRun {
    fn calls(&self) -> usize {
        self.model.requests.lock().unwrap().len()
    }

    #[track_caller]
    fn assert_refused(&self, calls: usize) {
        assert_eq!(self.gate.status, PrGateStatus::Escalated, "{:?}", self.gate);
        assert_eq!(self.gate.status_detail.as_deref(), Some(REFUSED));
        assert_eq!(self.calls(), calls);
        assert!(self.gate.reviews.is_empty());
        assert!(self.pusher.pushed.lock().unwrap().is_empty());
        assert!(self.scm.submitted_reviews.lock().unwrap().is_empty());
        assert!(self.recorded.contains(REFUSED));
        self.assert_nothing_echoed();
    }

    #[track_caller]
    fn assert_nothing_echoed(&self) {
        for secret in [token(), host_path()] {
            assert!(!self.recorded.contains(&secret), "echoed by the gate");
            for (_, prompt) in self.model.requests.lock().unwrap().iter() {
                assert!(!prompt.contains(&secret), "echoed to the model");
            }
        }
    }
}

/// Run a whole gate over a one-file change of about `lines` * 80 bytes.
async fn run_gate(
    kind: PrGateKind,
    policy: ScmPolicy,
    lines: usize,
    replies: Vec<Option<String>>,
) -> GateRun {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    let commit = |text: &str| {
        std::fs::write(repo.join("src/lib.rs"), text).unwrap();
        git_cmd(&repo, &["add", "."]);
        git_cmd(&repo, &["commit", "-m", "change"]);
        git_cmd(&repo, &["rev-parse", "HEAD"])
    };
    let base_sha = commit("pub fn v() -> i32 { 1 }\n");
    let branch = match kind {
        PrGateKind::PerRun => "feat/publication",
        PrGateKind::JobBranch => "lead/publication",
    };
    git_cmd(&repo, &["checkout", "-b", branch]);
    let head_sha = commit(&format!("// {}\n", "x".repeat(76)).repeat(lines));
    git_cmd(&repo, &["checkout", "main"]);
    let mirror = root.join("mirror.git");
    git_cmd(
        &root,
        &[
            "clone",
            "--bare",
            repo.to_str().unwrap(),
            mirror.to_str().unwrap(),
        ],
    );

    let store = Store::open(root.join("ledger")).unwrap();
    let (repo_cwd, base, head) = (
        repo.to_str().unwrap().to_owned(),
        base_sha.clone(),
        head_sha.clone(),
    );
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','test','codex_cli','[]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','hub','hub',?1,'p','test','now'),
                       ('w1','w1','worker',?1,'p','gpt-5.3-codex','now')",
                [&repo_cwd],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t1','hub',?1,'t1','{\"goal\":\"g\",\"allowed_paths\":[\"src/**\"]}','explicit_user',4,1,'active','now','now')",
                [&repo_cwd],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,result_sha,status,created_at,updated_at)
                 VALUES('r00000001','t1','hub','w1','req1',?1,'codex','gpt-5.3-codex','do it','origin','main',?2,?3,'done','now','now')",
                [&repo_cwd, &base, &head],
            )?;
            db.execute(
                "INSERT INTO run_publish_origins(run_id,urls_json,push_urls_json,captured_at)
                 VALUES('r00000001','[\"https://github.com/org/repo.git\"]','[]','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    store
        .set_review_policy(ReviewMode::DailyHeterogeneous, vec![], 1, policy)
        .unwrap();

    let state = root.join("state");
    std::fs::create_dir(&state).unwrap();
    let (host, model) = host_reviewer(&store, &state, replies);
    let scm = Arc::new(MockScmState::default());
    *scm.head_sha.lock().unwrap() = Some(head_sha.clone());
    *scm.base_sha.lock().unwrap() = base_sha.clone();
    let pusher = Arc::new(MockPusher::new());
    let deps = PrGateDeps {
        store: store.clone(),
        scm: Arc::new(MockScmClient {
            state: scm.clone(),
            polled: None,
        }),
        reviewer: Arc::new(host),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let request = RunPrGateRequest {
        kind,
        scm_policy: policy,
        merger_login: None,
        review_mode: Some(ReviewMode::DailyHeterogeneous),
        max_revise_rounds: None,
        run_id: "r00000001".into(),
        hub_session_id: Some("hub".into()),
        repo_cwd: Some(repo),
        cargo_target_dir: None,
        mirror_path: mirror,
        repo_slug: "org/repo".into(),
        branch: branch.into(),
        base_branch: "main".into(),
        base_sha,
        head_sha,
        pr_title: "Change v".into(),
        pr_body: String::new(),
        touched_paths: vec!["src/**".into()],
        is_high_risk: false,
        reviewers: vec![reviewer_spec()],
        work_list: None,
    };
    let result = run_pr_gate(&deps, request).await;
    let gate = store.list_pr_gates().unwrap().remove(0);
    let recorded = format!(
        "{result:?}\n{gate:?}\n{:?}",
        store.hub_messages("hub").unwrap()
    );
    result.unwrap();
    GateRun {
        gate,
        model,
        pusher,
        scm,
        recorded,
    }
}

async fn hosted(replies: Vec<Option<String>>) -> GateRun {
    run_gate(PrGateKind::PerRun, ScmPolicy::SingleAccount, 1, replies).await
}

#[tokio::test]
async fn safe_citation_is_published_after_one_call() {
    let safe = report("it compares the token family prefix", "APPROVE");
    let run = hosted(vec![reply("approve", &safe)]).await;
    assert_eq!(run.calls(), 1);
    assert_eq!(run.gate.reviews.len(), 1, "{:?}", run.gate);
    assert_eq!(run.gate.reviews[0].comments, safe);
    assert_eq!(run.pusher.pushed.lock().unwrap().len(), 1);
    let submitted = run.scm.submitted_reviews.lock().unwrap();
    assert_eq!(submitted.len(), 1);
    assert!(submitted[0].body.ends_with(&safe));
    let (system, prompt) = &run.model.requests.lock().unwrap()[0];
    assert!(system.contains("semantic description and a file:line reference"));
    assert!(!prompt.contains("Publication correction"));
}

#[tokio::test]
async fn unsafe_report_is_reworded_once_and_only_the_safe_text_is_published() {
    for secret in [token(), host_path()] {
        let unsafe_text = report(&format!("it matches `{secret}`"), "APPROVE WITH NITS");
        let safe = report("it matches the prefix semantically", "APPROVE WITH NITS");
        let run = hosted(vec![
            reply("approve", &unsafe_text),
            reply("approve", &safe),
            // Never reached: the budget is two calls.
            reply("approve", &safe),
        ])
        .await;
        assert_eq!(run.calls(), 2);
        run.assert_nothing_echoed();
        assert_eq!(run.gate.reviews.len(), 1, "{:?}", run.gate);
        assert_eq!(run.gate.reviews[0].verdict, ReviewVerdict::Approve);
        assert_eq!(run.gate.reviews[0].comments, safe);
        assert!(run.scm.submitted_reviews.lock().unwrap()[0]
            .body
            .ends_with(&safe));

        let requests = run.model.requests.lock().unwrap();
        assert_eq!(requests[0].0, requests[1].0);
        // The same review request, followed by the correction.
        let correction = requests[1].1.strip_prefix(&requests[0].1).unwrap();
        for needle in [
            "Publication correction",
            "must stay \"approve\"",
            "`VERDICT: APPROVE WITH NITS`",
            "src/lib.rs:1",
            "[line withheld by host]",
            "`v` has no callers",
        ] {
            assert!(correction.contains(needle), "missing {needle}");
        }
    }
}

#[tokio::test]
async fn reworded_revision_keeps_its_blocking_finding_and_verdict() {
    let unsafe_text = report(&format!("it matches `{}`", token()), "REQUEST CHANGES");
    let safe = report("it matches the token prefix", "REQUEST CHANGES");
    let run = hosted(vec![reply("revise", &unsafe_text), reply("revise", &safe)]).await;
    assert_eq!(run.calls(), 2);
    assert_eq!(run.gate.status, PrGateStatus::ReviseRequested);
    assert_eq!(run.gate.reviews[0].verdict, ReviewVerdict::Revise);
    assert!(run.gate.reviews[0].comments.contains(FINDING));
    assert!(run.pusher.pushed.lock().unwrap().is_empty());
    run.assert_nothing_echoed();
}

#[tokio::test]
async fn a_second_unsafe_report_fails_closed_after_two_calls() {
    for kind in [PrGateKind::PerRun, PrGateKind::JobBranch] {
        let run = run_gate(
            kind,
            ScmPolicy::SingleAccount,
            1,
            vec![
                reply("approve", &report(&token(), "APPROVE")),
                reply("approve", &report(&host_path(), "APPROVE")),
                reply("approve", &report("safe", "APPROVE")),
            ],
        )
        .await;
        run.assert_refused(2);
    }
}

#[tokio::test]
async fn a_correction_that_is_not_only_a_rewording_is_refused() {
    let approve = reply("approve", &report(&token(), "APPROVE"));
    let nits = reply("approve", &report(&token(), "APPROVE WITH NITS"));
    let revise = reply("revise", &report(&token(), "REQUEST CHANGES"));
    let safe = |conclusion: &str| report("the token prefix", conclusion);
    let cases = [
        // A changed verdict, in both directions, and a changed conclusion.
        (&revise, reply("approve", &safe("APPROVE"))),
        (&approve, reply("revise", &safe("REQUEST CHANGES"))),
        (&nits, reply("approve", &safe("APPROVE"))),
        // A verdict line that contradicts the structured verdict.
        (&revise, reply("revise", &safe("APPROVE"))),
        // A lost section, a lost finding, a copied marker, lost coverage.
        (
            &approve,
            reply("approve", &safe("APPROVE").replace("## Callers", "Callers")),
        ),
        (
            &revise,
            reply("revise", "Fixed the wording.\n\nVERDICT: REQUEST CHANGES"),
        ),
        (
            &approve,
            reply("approve", &report("[line withheld by host]", "APPROVE")),
        ),
        (
            &approve,
            reply_with_files("approve", &safe("APPROVE"), &["src/other.rs"]),
        ),
        // An unreadable reply and a provider error.
        (&approve, Some("not json".into())),
        (&approve, None),
    ];
    for (first, second) in cases {
        hosted(vec![first.clone(), second]).await.assert_refused(2);
    }
}

#[tokio::test]
async fn an_unsafe_approval_without_every_section_gets_no_second_chance() {
    let incomplete = report(&token(), "APPROVE").replace("## Callers", "Callers");
    let run = hosted(vec![
        reply("approve", &incomplete),
        reply("approve", &report("safe", "APPROVE")),
    ])
    .await;
    run.assert_refused(1);
}

#[tokio::test]
async fn parse_and_coverage_retries_share_the_two_call_budget() {
    let safe = report("safe", "APPROVE");
    for first in [
        Some("not json".to_owned()),
        reply_with_files("approve", &safe, &[]),
    ] {
        let run = hosted(vec![
            first.clone(),
            reply("approve", &report(&token(), "APPROVE")),
            reply("approve", &safe),
        ])
        .await;
        run.assert_refused(2);
        let run = hosted(vec![first, reply("approve", &safe)]).await;
        assert_eq!(run.calls(), 2);
        assert_eq!(run.gate.reviews[0].comments, safe);
        let requests = run.model.requests.lock().unwrap();
        assert_eq!(requests[0], requests[1], "the existing retry is unchanged");
    }
    let run = hosted(vec![Some("not json".into()), Some("not json".into())]).await;
    assert_eq!(run.calls(), 2);
    assert_eq!(run.gate.status, PrGateStatus::Escalated);
    assert_ne!(run.gate.status_detail.as_deref(), Some(REFUSED));
}

#[tokio::test]
async fn safe_parts_that_are_too_long_together_are_refused_by_the_final_check() {
    // Two parts of the diff, each with a report under the 64 KiB limit.
    let long = report(&"long evidence ".repeat(3000), "APPROVE");
    assert!(long.len() < 64 * 1024 && long.len() * 2 > 64 * 1024);
    let run = run_gate(
        PrGateKind::PerRun,
        ScmPolicy::SingleAccount,
        900,
        vec![reply("approve", &long), reply("approve", &long)],
    )
    .await;
    run.assert_refused(2);
    let requests = run.model.requests.lock().unwrap();
    assert!(requests[0].1.contains("this is part 1."));
    assert!(requests[1].1.contains("this is part 2."));
    assert!(!requests[1].1.contains("Publication correction"));
}

#[tokio::test]
async fn a_local_gate_keeps_an_unsafe_report_without_a_retry() {
    let unsafe_text = report(&token(), "APPROVE");
    let run = run_gate(
        PrGateKind::PerRun,
        ScmPolicy::LocalOnly,
        1,
        vec![
            reply("approve", &unsafe_text),
            reply("approve", &report("safe", "APPROVE")),
        ],
    )
    .await;
    assert_eq!(run.calls(), 1);
    assert_eq!(run.gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(run.gate.reviews[0].comments, unsafe_text);
    assert!(run.pusher.pushed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn hub_route_escalates_a_repeatedly_unsafe_review_without_echoing_it() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            1,
            ScmPolicy::SingleAccount,
        )
        .unwrap();
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    let pusher = Arc::new(MockPusher::new());
    hub.set_pusher(pusher.clone());
    let unsafe_reply = reply("revise", &report(&host_path(), "REQUEST CHANGES"));
    let (host, model) = host_reviewer(
        &hub.store,
        dir.path(),
        vec![unsafe_reply.clone(), unsafe_reply],
    );
    hub.set_reviewer(Arc::new(host));
    hub.set_default_reviewers(vec![reviewer_spec()]);
    let response = daemon_router(&hub)
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({}),
        ))
        .await
        .unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    let gate_id = hub.store.list_pr_gates().unwrap()[0].id.clone();
    hub.wait_pr_gate(&gate_id).await;
    let gate = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert_eq!(gate.status_detail.as_deref(), Some(REFUSED));
    assert_eq!(model.requests.lock().unwrap().len(), 2);
    assert!(pusher.pushed.lock().unwrap().is_empty());
    let notices = format!("{:?}", hub.store.hub_messages("hub").unwrap());
    assert!(notices.contains(REFUSED));
    assert!(!notices.contains(&host_path()));
    hub.close().await;
}
