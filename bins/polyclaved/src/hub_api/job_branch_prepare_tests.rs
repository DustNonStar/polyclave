//! `prepare_job_branch` through the real tool dispatch, store, mirror and Git.
use super::tests::{git_cmd, setup_git_run_fixture, setup_two_run_job_branch_fixture, test_hub};
use super::*;
use polyclave_core::mirror::MirrorManager;
use polyclave_store::ControlMode;

const JOB: &str = "lead/prepared";

struct Fixture {
    dir: tempfile::TempDir,
    hub: Hub,
    repo: PathBuf,
    ticket: &'static str,
    run: String,
    base: String,
    source: String,
}

/// Everything a refused call must leave alone.
#[derive(Debug, PartialEq)]
struct State {
    refs: String,
    head: String,
    status: String,
    rows: Vec<i64>,
    scratch: usize,
}

impl Fixture {
    /// One R1-verified Run with one commit that changes `src/lib.rs`.
    async fn one_run() -> Self {
        let (dir, hub, _rx) = test_hub().await;
        let (run, base, source) = setup_git_run_fixture(dir.path(), &hub);
        Self::new(dir, hub, "t-gate", run, base, source)
    }

    /// Two chained Runs; the second one started on the job branch `lead/two`.
    async fn two_runs() -> Self {
        let (dir, hub, _rx) = test_hub().await;
        let (_, _, run, base, _, source) =
            setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/two");
        Self::new(dir, hub, "t-b2", run, base, source)
    }

    fn new(
        dir: tempfile::TempDir,
        hub: Hub,
        ticket: &'static str,
        run: String,
        base: String,
        source: String,
    ) -> Self {
        let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
        Self {
            dir,
            hub,
            repo,
            ticket,
            run,
            base,
            source,
        }
    }

    fn git(&self, args: &[&str]) -> String {
        git_cmd(&self.repo, args)
    }

    fn commit_on_main(&self, file: &str, text: &str) -> String {
        std::fs::write(self.repo.join(file), text).unwrap();
        self.git(&["add", "."]);
        self.git(&["commit", "-m", "main moved"]);
        self.git(&["rev-parse", "refs/heads/main"])
    }

    fn tip(&self, branch: &str) -> Option<String> {
        MirrorManager::branch_tip_oid(&self.repo, branch).unwrap()
    }

    fn sql(&self, sql: &str) {
        let sql = sql.to_owned();
        self.hub
            .store
            .write(move |db| Ok(db.execute_batch(&sql)?))
            .unwrap();
    }

    fn scope(&self, session: &str, role: &str) -> ToolScope {
        ToolScope::new(1, session, role, self.repo.to_str().unwrap())
    }

    fn args(&self) -> Value {
        json!({"ticket_id": self.ticket, "run_id": self.run, "job_branch": JOB})
    }

    async fn call(&self, args: Value) -> HubResult<Value> {
        self.hub
            .execute_tool(
                self.scope("hub", "hub"),
                "prepare_job_branch".into(),
                args,
                Stop::default(),
            )
            .await
    }

    fn state(&self) -> State {
        let rows = [
            "ticket_replay_commits",
            "pr_gates",
            "pr_reviews",
            "pr_gate_checks",
            "runs",
        ]
        .map(|table| {
            self.hub
                .store
                .read(|db| {
                    Ok(db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
                })
                .unwrap()
        });
        State {
            refs: self.git(&["for-each-ref"]),
            head: self.git(&["symbolic-ref", "HEAD"]),
            status: self.git(&["status", "--porcelain"]),
            rows: rows.to_vec(),
            scratch: std::fs::read_dir(self.dir.path().join("commit-stage"))
                .unwrap()
                .count(),
        }
    }

    async fn refused(&self, args: Value, reason: &str) {
        let before = self.state();
        match self.call(args.clone()).await {
            Err(Error::Refused(message)) => {
                assert!(message.contains(reason), "{args}: {message}");
            }
            other => panic!("{args} must be refused with {reason:?}: {other:?}"),
        }
        assert_eq!(self.state(), before, "{args}");
    }

    /// The gate's own checks accept the branch, and it holds `count` commits.
    fn assert_gate_accepts(&self, main: &str, head: &str, count: usize) {
        let mirror = self.hub.runs.git.mirror_path(&self.repo);
        assert_eq!(
            self.hub
                .runs
                .git
                .resolve_job_branch_range(&self.repo, &mirror, "main", JOB)
                .unwrap(),
            (main.to_owned(), head.to_owned())
        );
        polyclave_hub::pr_gate::verify_job_branch_ticket_ownership(
            &self.hub.store,
            self.ticket,
            &self.repo,
            Some(&mirror),
            main,
            head,
        )
        .unwrap();
        let commits = MirrorManager::commit_range_hashes_in_dir(&mirror, main, head).unwrap();
        assert_eq!(commits.len(), count);
    }
}

#[tokio::test]
async fn a_result_ahead_of_main_becomes_the_job_branch_unchanged() {
    let f = Fixture::one_run().await;
    let before = f.state();
    let out = f.call(f.args()).await.unwrap();
    for (key, value) in [
        ("ticket_id", f.ticket),
        ("run_id", &f.run),
        ("source_run_id", &f.run),
        ("source_sha", &f.source),
        ("base_branch", "main"),
        ("base_sha", &f.base),
        ("job_branch", JOB),
        ("head_sha", &f.source),
    ] {
        assert_eq!(out[key], value, "{key}");
    }
    assert_eq!(
        (&out["replayed"], &out["updated"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(f.tip(JOB).as_ref(), Some(&f.source));
    f.assert_gate_accepts(&f.base, &f.source, 1);

    // The new branch is the only difference, and asking again adds none.
    let after = f.state();
    let again = f.call(f.args()).await.unwrap();
    assert_eq!(again["updated"], false);
    assert_eq!(again["head_sha"], out["head_sha"]);
    assert_eq!(f.state(), after);
    f.git(&["update-ref", "-d", &format!("refs/heads/{JOB}")]);
    assert_eq!(f.state(), before);
    f.hub.close().await;
}

#[tokio::test]
async fn a_moved_main_gets_a_registered_replay_that_the_gate_accepts() {
    let f = Fixture::one_run().await;
    let remote = f.dir.path().join("remote.git");
    std::fs::create_dir(&remote).unwrap();
    git_cmd(&remote, &["init", "--bare", "--template="]);
    f.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    // Prepared while main had not moved: the branch holds the source itself.
    f.call(f.args()).await.unwrap();
    let main = f.commit_on_main("moved.txt", "one\n");

    let out = f.call(f.args()).await.unwrap();
    let head = out["head_sha"].as_str().unwrap().to_owned();
    assert_ne!(head, f.source);
    assert_eq!(out["replayed"], true);
    assert_eq!(out["previous_sha"], json!(f.source));
    assert_eq!(f.tip(JOB).as_ref(), Some(&head));
    assert_eq!(f.tip("main").as_ref(), Some(&main));
    assert_eq!(
        f.git(&["show", &format!("{head}:src/lib.rs")]),
        "pub fn v() -> i32 { 2 }"
    );
    let replays = f.hub.store.ticket_replays(f.ticket).unwrap();
    assert_eq!(replays.len(), 1);
    assert_eq!(
        (
            &replays[0].source_run_id,
            &replays[0].source_sha,
            &replays[0].base_sha,
            &replays[0].replay_sha
        ),
        (&f.run, &f.source, &main, &head)
    );
    assert_eq!(out["replay"], json!(replays[0]));
    f.assert_gate_accepts(&main, &head, 1);
    // The reviewer still learns which Run produced the replayed commit.
    let commits = [head.clone()];
    let repo = f.repo.to_str().unwrap();
    let work = derive_job_work_list(&f.hub.store, f.ticket, repo, &head, &commits);
    assert!(work.contains(&format!("- {} (main, done): do it", f.run)));

    // The unchanged gate admission takes the prepared branch as it is.
    f.hub
        .store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    let prepared = f.hub.prepare_pr_gate_run(PrGateRunInputs {
        kind: None,
        target_id: f.run.clone(),
        resume_gate_id: None,
        ticket_id: None,
        repo_cwd: None,
        hub_session_id: None,
        repo_slug: None,
        branch: Some(JOB.into()),
        job_branch: Some(JOB.into()),
        head_sha: None,
        pr_title: None,
        pr_body: None,
        is_high_risk: None,
        reviewers: None,
        review_mode: None,
        work_list: None,
    });
    let Ok((request, ..)) = prepared else {
        panic!("gate admission must accept the replayed branch");
    };
    assert_eq!(request.head_sha, head);

    let after = f.state();
    assert_eq!(f.call(f.args()).await.unwrap()["updated"], false);
    assert_eq!(f.state(), after);

    // Main moves once more: only the host's own earlier replay is replaced.
    let main = f.commit_on_main("moved.txt", "two\n");
    let next = f.call(f.args()).await.unwrap();
    assert_eq!(next["previous_sha"], json!(head));
    let head = next["head_sha"].as_str().unwrap();
    f.assert_gate_accepts(&main, head, 1);
    let state = f.state();
    assert_eq!(
        state.rows,
        [2, 0, 0, 0, 1],
        "no gate, review or Run appears"
    );
    assert_eq!(state.scratch, 0);
    assert_eq!(state.status, "");
    assert_eq!(git_cmd(&remote, &["for-each-ref"]), "", "nothing is pushed");
    f.hub.close().await;
}

#[tokio::test]
async fn a_chained_run_replays_every_commit_of_the_ticket_in_order() {
    let f = Fixture::two_runs().await;
    let main = f.commit_on_main("moved.txt", "one\n");
    let out = f.call(f.args()).await.unwrap();
    let head = out["head_sha"].as_str().unwrap();
    f.assert_gate_accepts(&main, head, 2);
    assert_eq!(
        f.git(&["log", "--format=%s", &format!("{main}..{head}")]),
        "task 2\ntask 1"
    );
    assert_eq!(f.tip("lead/two").as_ref(), Some(&f.source));
    f.hub.close().await;
}

#[tokio::test]
async fn a_replay_conflict_or_failed_ref_update_leaves_nothing_behind() {
    let f = Fixture::one_run().await;
    f.commit_on_main("src/lib.rs", "pub fn v() -> i32 { 3 }\n");
    f.refused(f.args(), "conflict").await;
    f.hub.close().await;

    // `lead/prepared/x` makes the ref `lead/prepared` impossible to create, so
    // the update fails after the replay was registered.
    let f = Fixture::one_run().await;
    f.commit_on_main("moved.txt", "one\n");
    f.git(&["branch", &format!("{JOB}/x")]);
    f.refused(f.args(), "").await;
    assert!(f.hub.store.ticket_replays(f.ticket).unwrap().is_empty());
    f.hub.close().await;

    // The result is already part of main.
    let f = Fixture::one_run().await;
    f.git(&["merge", "--ff-only", &f.source]);
    f.refused(f.args(), "no commits ahead").await;
    f.hub.close().await;
}

#[tokio::test]
async fn a_foreign_commit_in_the_source_range_refuses_before_any_change() {
    let f = Fixture::two_runs().await;
    // The first commit no longer has a verified receipt behind it.
    f.sql("UPDATE results SET accepted=0 WHERE run_id='rb0000001'");
    f.refused(f.args(), "does not belong to ticket t-b2").await;
    f.commit_on_main("moved.txt", "one\n");
    f.refused(f.args(), "does not belong to ticket t-b2").await;
    f.hub.close().await;
}

#[tokio::test]
async fn a_branch_this_ticket_did_not_prepare_is_never_overwritten() {
    let f = Fixture::one_run().await;
    f.git(&["branch", JOB, "main"]);
    f.refused(f.args(), "already points to").await;
    let main = f.commit_on_main("moved.txt", "one\n");
    f.refused(f.args(), "already points to").await;

    // Another Ticket's registered replay is just as foreign.
    f.git(&["update-ref", &format!("refs/heads/{JOB}"), &main]);
    f.sql(&format!(
        "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
           SELECT 't-other',hub_session_id,repo_cwd,'o',mandate_json,source_kind,'active','now','now' FROM tickets;
         INSERT INTO ticket_replay_commits VALUES('{main}','t-other','{}','{}','{}','now');",
        f.run, f.source, f.base
    ));
    f.refused(f.args(), "already points to").await;

    // Checked out somewhere: moving the ref would make that worktree dirty.
    f.git(&["update-ref", &format!("refs/heads/{JOB}"), &f.source]);
    let linked = f.dir.path().join("linked");
    f.git(&["worktree", "add", linked.to_str().unwrap(), JOB]);
    f.refused(f.args(), "checked out").await;
    f.hub.close().await;
}

#[tokio::test]
async fn only_an_exact_accepted_receipt_authorizes_a_source() {
    for change in [
        "UPDATE runs SET result_source='user', resolution='accept'",
        "UPDATE runs SET status='needs_review'",
        "UPDATE runs SET status='failed'",
        "UPDATE runs SET status='interrupted'",
        "UPDATE runs SET detail='no_receipt'",
        "UPDATE runs SET result_sha=NULL",
        "UPDATE runs SET result_sha=base_sha",
        "UPDATE results SET accepted=0",
        "DELETE FROM results",
    ] {
        let f = Fixture::one_run().await;
        f.sql(change);
        f.refused(f.args(), "no R1-verified result").await;
        f.hub.close().await;
    }
}

#[tokio::test]
async fn another_session_project_ticket_or_run_is_refused() {
    const UNKNOWN: &str = "unknown run or ticket";
    let with = |f: &Fixture, key: &str, value: &str| {
        let mut args = f.args();
        args[key] = json!(value);
        args
    };
    let f = Fixture::one_run().await;
    f.sql(
        "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
           SELECT 't-other',hub_session_id,repo_cwd,'o',mandate_json,source_kind,'active','now','now' FROM tickets;",
    );
    f.refused(with(&f, "ticket_id", "t-other"), UNKNOWN).await;
    f.refused(with(&f, "ticket_id", "t-none"), UNKNOWN).await;
    f.refused(with(&f, "run_id", "r-none"), UNKNOWN).await;
    // The Worker's session is a real session, but not this Ticket's Hub.
    let before = f.state();
    let other = f.scope("w-gate", "hub");
    assert!(matches!(
        f.hub.call_tool(&other, "prepare_job_branch", f.args()).await,
        Err(Error::Refused(message)) if message.contains(UNKNOWN)
    ));
    // A supplied path must be the caller's own project.
    let elsewhere = with(&f, "repo_cwd", f.dir.path().to_str().unwrap());
    assert!(matches!(f.call(elsewhere).await, Err(Error::Policy)));
    // A commit id is not an argument.
    assert!(matches!(
        f.call(with(&f, "source_sha", &f.source)).await,
        Err(Error::Policy)
    ));
    assert_eq!(f.state(), before);

    let path = f.dir.path().to_str().unwrap().replace('\'', "''");
    for (change, reason) in [
        (format!("UPDATE runs SET repo_cwd='{path}'"), UNKNOWN),
        (format!("UPDATE tickets SET repo_cwd='{path}'"), UNKNOWN),
        ("UPDATE tickets SET hub_session_id='w-gate'".into(), UNKNOWN),
        ("UPDATE runs SET hub_session_id='w-gate'".into(), UNKNOWN),
        ("UPDATE tickets SET status='done'".into(), "not active"),
        ("UPDATE tickets SET status='cancelled'".into(), "not active"),
    ] {
        let f = Fixture::one_run().await;
        f.sql(&change);
        f.refused(f.args(), reason).await;
        f.hub.close().await;
    }
    f.hub.close().await;
}

#[tokio::test]
async fn invalid_branch_names_are_refused() {
    let f = Fixture::one_run().await;
    for name in [
        "",
        "main",
        "lead/",
        "lead/ ",
        "lead/a b",
        "lead/a..b",
        "lead/a.lock",
        "refs/heads/lead/a",
        "polyclave/ra0000ad1",
    ] {
        let mut args = f.args();
        args["job_branch"] = json!(name);
        f.refused(args, "").await;
    }
    f.hub.close().await;
}

#[tokio::test]
async fn only_an_internal_hub_that_is_not_paused_may_prepare_a_branch() {
    let f = Fixture::one_run().await;
    let before = f.state();
    for role in ["manager", "worker", "reviewer"] {
        let scope = f.scope("hub", role);
        let name = "prepare_job_branch";
        assert!(matches!(
            f.hub.call_tool(&scope, name, f.args()).await,
            Err(Error::Policy)
        ));
        assert!(matches!(
            f.hub
                .execute_tool(scope, name.into(), f.args(), Stop::default())
                .await,
            Err(Error::Policy)
        ));
    }
    assert_eq!(f.state(), before);

    f.hub.store.set_pause(true, None).unwrap();
    f.refused(f.args(), "paused").await;
    f.hub.store.set_pause(false, None).unwrap();

    let repo = f.repo.to_str().unwrap();
    let mode = |mode| {
        f.hub
            .store
            .set_project_control_state(repo, mode, None, Some("lead"))
            .unwrap()
    };
    mode(ControlMode::ExternalHub);
    f.refused(f.args(), "external_hub").await;
    mode(ControlMode::InternalHub);
    f.call(f.args()).await.unwrap();
    f.hub.close().await;
}
