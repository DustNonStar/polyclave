use super::*;

#[tokio::test]
async fn job_branch_ownership_validates_every_commit_at_admission_resume_and_approval() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/owned-check");
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    // 1. A range containing only this Ticket's verified Runs passes admission.
    let clean_inputs = || PrGateRunInputs {
        target_id: run2_id.clone(),
        hub_session_id: None,
        repo_slug: None,
        branch: Some("lead/owned-check".into()),
        job_branch: Some("lead/owned-check".into()),
        head_sha: None,
        pr_title: None,
        pr_body: None,
        is_high_risk: None,
        reviewers: None,
        review_mode: None,
        work_list: None,
    };
    assert!(hub.prepare_pr_gate_run(clean_inputs()).is_ok());

    // 2. A range with one commit from ANOTHER Ticket's Run is refused at admission,
    // even though `run2` (`t-b2`) already names `lead/owned-check` as `base_branch`.
    let work_other = dir.path().join("work-other-ticket");
    git_cmd(
        dir.path(),
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work_other.to_str().unwrap(),
        ],
    );
    git_cmd(&work_other, &["config", "core.autocrlf", "false"]);
    git_cmd(&work_other, &["config", "core.eol", "lf"]);
    git_cmd(&work_other, &["config", "user.name", "Other"]);
    git_cmd(
        &work_other,
        &["config", "user.email", "other@example.invalid"],
    );
    git_cmd(&work_other, &["checkout", "lead/owned-check"]);
    std::fs::write(work_other.join("src/other.rs"), "pub fn other() {}\n").unwrap();
    git_cmd(&work_other, &["add", "."]);
    git_cmd(&work_other, &["commit", "-m", "other ticket commit"]);
    let other_ticket_sha = git_cmd(&work_other, &["rev-parse", "HEAD"]);
    git_cmd(
        &work_other,
        &[
            "push",
            repo.to_str().unwrap(),
            "HEAD:refs/heads/lead/owned-check",
        ],
    );

    let repo_str = repo.to_str().unwrap().to_owned();
    let other_sha_db = other_ticket_sha.clone();
    let c2_db = c2_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-other','OtherWorker','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-other','hub',?1,'Other Ticket','{\"goal\":\"other\",\"allowed_paths\":[\"src/**\"]}','explicit_user',2,1,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES('r-other-1','t-other','hub','w-other','req-other',?1,'codex','gpt-5','other task',?1,'lead/owned-check',?2,?3,?3,'done',91,'agent','now','now')",
                params![repo_str, c2_db, other_sha_db],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(91,'r-other-1',1,'agent/r-other-1/a1',?1,'completed','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(91,'w-other','r-other-1',91,'start','completed','authorized','host','boot','tok-91','now','now')",
                [],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES('r-other-1',91,91,1,?1,'now')",
                [format!("{{\"sha\":\"{other_sha_db}\",\"tests\":null}}")],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);
    let foreign_ticket_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/owned-check" }),
        ))
        .await
        .unwrap();
    assert_eq!(foreign_ticket_res.status(), StatusCode::BAD_REQUEST);
    let foreign_ticket_body: Value = serde_json::from_slice(
        &foreign_ticket_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert!(
        foreign_ticket_body["message"]
            .as_str()
            .is_some_and(|m| m.contains(&other_ticket_sha)),
        "expected foreign commit {other_ticket_sha} in {foreign_ticket_body:?}"
    );

    // 3. Reset lead/owned-check to c2_sha, then add an unrelated hand commit: also refused, naming it.
    git_cmd(
        &repo,
        &["update-ref", "refs/heads/lead/owned-check", &c2_sha],
    );
    git_cmd(&work_other, &["checkout", &c2_sha]);
    std::fs::write(work_other.join("src/hand.rs"), "pub fn hand() {}\n").unwrap();
    git_cmd(&work_other, &["add", "."]);
    git_cmd(&work_other, &["commit", "-m", "unrelated hand commit"]);
    let hand_sha = git_cmd(&work_other, &["rev-parse", "HEAD"]);
    git_cmd(
        &work_other,
        &[
            "push",
            repo.to_str().unwrap(),
            "HEAD:refs/heads/lead/owned-check",
        ],
    );

    let hand_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/owned-check" }),
        ))
        .await
        .unwrap();
    assert_eq!(hand_res.status(), StatusCode::BAD_REQUEST);
    let hand_body: Value =
        serde_json::from_slice(&hand_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        hand_body["message"]
            .as_str()
            .is_some_and(|m| m.contains(&hand_sha)),
        "expected hand commit {hand_sha} in {hand_body:?}"
    );

    // 4. Reset lead/owned-check to c2_sha, admit an existing gate in AwaitingChecks,
    // then add a foreign commit to lead/owned-check: resume (both prepare_pr_gate_run
    // and recover_job_branch_gates) is refused and names the foreign commit.
    git_cmd(
        &repo,
        &["update-ref", "refs/heads/lead/owned-check", &c2_sha],
    );
    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/owned-check".into(),
                base_branch: "main".into(),
                base_sha: base_sha.clone(),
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
                comments: "## Callers\nNone.\n\n## Safety constraints\nSafe.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::AwaitingChecks)
        .unwrap();

    // Inject the hand commit onto `lead/owned-check` after the gate was admitted.
    git_cmd(
        &repo,
        &["update-ref", "refs/heads/lead/owned-check", &hand_sha],
    );

    let existing_http = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{}/run", gate.id),
            json!({ "branch": "lead/owned-check" }),
        ))
        .await
        .unwrap();
    assert_eq!(existing_http.status(), StatusCode::BAD_REQUEST);
    let existing_body: Value = serde_json::from_slice(
        &existing_http
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert!(
        existing_body["message"]
            .as_str()
            .is_some_and(|m| m.contains(&hand_sha)),
        "expected foreign commit {hand_sha} on existing-gate bypass check: {existing_body:?}"
    );

    hub.recover_job_branch_gates().await;
    let after_recover = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        after_recover.status,
        polyclave_proto::PrGateStatus::Escalated
    );
    assert!(
        after_recover
            .status_detail
            .as_deref()
            .is_some_and(|d| d.contains(&hand_sha)),
        "{after_recover:?}"
    );

    // 5. Approval before local merge also refuses when lead/<job> gained a foreign commit.
    let gate2 = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id,
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/owned-check".into(),
                base_branch: "main".into(),
                base_sha: base_sha.clone(),
                head_sha: c2_sha.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate2.id, polyclave_proto::PrGateStatus::Reviewing)
        .unwrap();
    hub.store
        .record_pr_review(
            &gate2.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: c2_sha.clone(),
                verdict: ReviewVerdict::Approve,
                comments: "## Callers\nNone.\n\n## Safety constraints\nSafe.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate2.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate2.id, &c2_sha).unwrap();

    let approve_err = hub
        .approve_pr_gate(&gate2.id, &c2_sha, Some("hub".into()))
        .await
        .unwrap_err();
    assert!(
        matches!(&approve_err, Error::Http { status: 409, detail } if detail.contains(&hand_sha)),
        "{approve_err:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), base_sha);

    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_failing_check_stays_awaiting_checks_and_retries_through_run_route() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, _base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/retry-checks");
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

    let review_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    struct CountingReviewer(Arc<std::sync::atomic::AtomicUsize>);
    impl polyclave_hub::pr_gate::ReviewerExecutor for CountingReviewer {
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
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async {
                Ok(polyclave_hub::pr_gate::ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: "## Callers\nNone.\n\n## Safety constraints\nSafe.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                })
            })
        }
    }
    hub.set_reviewer(Arc::new(CountingReviewer(review_calls.clone())));

    let check_cache = hub.runs.shared_cargo_target_dir(&repo);
    std::fs::create_dir_all(&check_cache).unwrap();
    let check_cache = polyclave_os::canonical_real_path(&check_cache).unwrap();
    let counter_file = check_cache.join("pass-count.txt");
    let marker_file = check_cache.join("fixed-marker.txt");
    let pass_cmd = polyclave_hub::pr_gate::HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            format!("echo pass >> '{}' && echo first-ok", counter_file.display()),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let retry_cmd = polyclave_hub::pr_gate::HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            format!(
                "test -f '{}' || {{ echo missing-marker >&2; exit 4; }}",
                marker_file.display()
            ),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let retry_cmd_display = retry_cmd.display_command();
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![pass_cmd, retry_cmd]),
    ));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/retry-checks" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    let failed = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(failed.status, polyclave_proto::PrGateStatus::AwaitingChecks);
    assert!(
        failed
            .status_detail
            .as_deref()
            .is_some_and(|d| d.contains(&retry_cmd_display)),
        "{:?}",
        failed.status_detail
    );
    assert_eq!(failed.host_checks.len(), 2);
    assert!(failed.host_checks[0].passed);
    assert!(!failed.host_checks[1].passed);

    // Fix the cause and retry through the existing gate run/resume route (`POST /api/pr-gates/{gate_id}/run`).
    std::fs::write(&marker_file, "ok").unwrap();
    let retry_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/run"),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(retry_res.status(), StatusCode::OK);
    let retry_json: Value =
        serde_json::from_slice(&retry_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(retry_json["id"], gate_id);
    hub.wait_pr_gate(&gate_id).await;

    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(settled.head_sha, c2_sha);
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), 1);
    assert_eq!(
        review_calls.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "retry must not re-run review"
    );
    assert_eq!(
        std::fs::read_to_string(&counter_file)
            .unwrap()
            .lines()
            .count(),
        1,
        "already-passed check must not re-run"
    );
    assert_eq!(settled.host_checks.len(), 2);
    assert!(settled.host_checks.iter().all(|c| c.passed));

    hub.close().await;
}

#[tokio::test]
async fn job_branch_host_checks_default_off_allows_local_approval_and_setting_hidden_from_tools() {
    // 1. Assert no Worker, Hub, or Lead MCP tool schema offers the host-checks setting.
    for schema_list in [
        polyclave_adapters::mcp::worker_tool_definitions(false, true, false),
        polyclave_adapters::mcp::worker_tool_definitions(false, false, true),
        polyclave_adapters::mcp::worker_tool_definitions(true, false, false),
        tools::tool_list(true),
        tools::tool_list(false),
        crate::lead_mcp_tools::lead_tool_list()
            .as_array()
            .unwrap()
            .clone(),
    ] {
        let serialized = serde_json::to_string(&schema_list).unwrap();
        for forbidden in [
            "job_branch_host_checks",
            "host_checks_enabled",
            "enable_host_checks",
            "run_host_checks",
        ] {
            assert!(
                !serialized.contains(forbidden),
                "tool schema must not expose {forbidden}: {serialized}"
            );
        }
    }

    // 2. Default-off project: gate stops at awaiting_human_approval with clear detail,
    // records no check as passed, and still permits local approval/merge.
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, _base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/default-off-approve");
    assert!(!hub
        .store
        .job_branch_host_checks_enabled(repo.to_str().unwrap())
        .unwrap());
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/default-off-approve" }),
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
    assert_eq!(
        awaiting.status_detail.as_deref(),
        Some("host checks not run: sandboxing not yet available")
    );
    assert!(awaiting.host_checks.is_empty());

    let approve_res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);
    let merged: Value =
        serde_json::from_slice(&approve_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(merged["status"], "merged");
    assert!(
        merged["status_detail"]
            .as_str()
            .is_some_and(|d| d.contains("host checks not run")),
        "{merged:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c2_sha);

    hub.close().await;
}
