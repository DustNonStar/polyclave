use super::*;

#[tokio::test]
async fn blind_job_review_uses_candidate_material_not_review_history_or_live_plan() {
    #[derive(Default)]
    struct Capture(Mutex<Vec<String>>);
    impl ReviewerExecutor for Capture {
        fn check_available(&self, _spec: &ReviewerSpec) -> HubResult<()> {
            Ok(())
        }

        fn run_review<'a>(
            &'a self,
            req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, HubResult<ReviewOutcome>> {
            assert!(req.cross_review_summary.is_none());
            self.0
                .lock()
                .unwrap()
                .push(polyclave_hub::pr_gate::build_reviewer_prompt(&req, None));
            ApprovingB2Reviewer.run_review(req)
        }
    }

    let (dir, hub, _rx) = test_hub().await;
    let plan = dir.path().join("repo/docs/superpowers/plans/current.md");
    std::fs::create_dir_all(plan.parent().unwrap()).unwrap();
    std::fs::write(&plan, "candidate-plan-constraint").unwrap();
    let (_, _, run2, _, _, head) = setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/blind");
    std::fs::write(&plan, "unpublished-draft").unwrap();
    hub.store.write(|db| {
        // Gate-generated revision instructions contain the previous seat's feedback.
        db.execute_batch(
            "UPDATE runs SET instructions='task 1 see docs/superpowers/plans/current.md' WHERE id='rb0000001';
             UPDATE runs SET request_id='gate-revise-g1-1', instructions='Address the following PR review comments on job branch lead/blind: prior-seat-verdict' WHERE id='rb0000002';
             INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
             SELECT 'w-prior','Prior','worker',vendor,repo_cwd,profile_id,provider_model,'now'
             FROM sessions WHERE id='w-b2-2';
             INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                               mirror_remote,base_branch,base_sha,status,review_only,created_at,updated_at)
             SELECT 'r-prior',ticket_id,hub_session_id,'w-prior','old-review',repo_cwd,vendor,'prior-blind-instructions',
                    mirror_remote,base_branch,base_sha,'done',1,'now','now' FROM runs WHERE id='rb0000002';"
        )?;
        Ok(())
    }).unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    let capture = Arc::new(Capture::default());
    hub.set_reviewer(capture.clone());
    let response = daemon_router(&hub)
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2}/run"),
            json!({"branch":"lead/blind"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let gate: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate["id"].as_str().unwrap();
    hub.wait_pr_gate(gate_id).await;
    let gate = hub.store.pr_gate(gate_id).unwrap();
    assert_eq!(gate.head_sha, head);
    let prompt = capture
        .0
        .lock()
        .unwrap()
        .first()
        .cloned()
        .expect("blind prompt");
    assert!(prompt.contains("pub fn one()") && prompt.contains("pub fn two()"));
    let Ok((resumed, _)) = hub.prepare_job_branch_resume(&gate) else {
        panic!("expected the same candidate on recovery");
    };
    for material in [&prompt[..], resumed.work_list.as_deref().unwrap()] {
        assert!(material.contains("deliver local_only job") && material.contains("task 1"));
        let unexpected: Vec<_> = [
            "prior-seat-verdict",
            "prior-blind-instructions",
            "unpublished-draft",
        ]
        .into_iter()
        .filter(|marker| material.contains(marker))
        .collect();
        assert!(unexpected.is_empty(), "unexpected material: {unexpected:?}");
        assert!(material.contains("candidate-plan-constraint"));
    }
    hub.close().await;
}

#[tokio::test]
async fn codex_tier_host_route_validates_and_clears() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let path = "/api/settings/codex-service-tier";
    for (tier, status, expected) in [
        (json!("unknown"), StatusCode::BAD_REQUEST, json!(null)),
        (json!("priority"), StatusCode::OK, json!("priority")),
        (json!(null), StatusCode::OK, json!(null)),
    ] {
        let mut request = authed_post(path, json!({"codex_service_tier": tier}));
        *request.method_mut() = axum::http::Method::PUT;
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status);
        let response = app.clone().oneshot(authed_get(path)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["codex_service_tier"], expected);
    }
}

#[test]
fn codex_tier_is_hidden_from_all_tool_schemas() {
    for schema in [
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
        assert!(!serde_json::to_string(&schema)
            .unwrap()
            .contains("codex_service_tier"));
    }
}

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
        resume_gate_id: None,
        ticket_id: None,
        repo_cwd: None,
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

    // 2. Explicit opt-out project: gate stops at awaiting_human_approval with clear detail,
    // records no check as passed, and still permits local approval/merge.
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, _base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/default-off-approve");
    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), false)
        .unwrap();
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
        Some(polyclave_hub::pr_gate::DISABLED_HOST_CHECKS_REASON)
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

struct SeedJobBranchRun<'a> {
    dir: &'a FsPath,
    hub: &'a Hub,
    repo: &'a FsPath,
    hub_session_id: &'a str,
    ticket_id: &'a str,
    worker_id: &'a str,
    run_id: &'a str,
    attempt_id: i64,
    job_branch: &'a str,
    base_sha: &'a str,
    file_rel: &'a str,
}

fn seed_ticket_job_branch_run(seed: SeedJobBranchRun<'_>) -> String {
    let SeedJobBranchRun {
        dir,
        hub,
        repo,
        hub_session_id,
        ticket_id,
        worker_id,
        run_id,
        attempt_id,
        job_branch,
        base_sha,
        file_rel,
    } = seed;
    let repo_str = repo.to_str().unwrap().to_owned();
    let mirrors = MirrorManager::new(dir).unwrap();
    let run_git = mirrors.admit(repo, run_id, "main").unwrap();
    let work = dir.join(format!("work-{run_id}"));
    git_cmd(
        dir,
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            &repo_str,
            work.to_str().unwrap(),
        ],
    );
    git_cmd(&work, &["config", "core.autocrlf", "false"]);
    git_cmd(&work, &["config", "core.eol", "lf"]);
    git_cmd(&work, &["config", "user.name", "Worker"]);
    git_cmd(&work, &["config", "user.email", "worker@example.invalid"]);
    let target_file = work.join(file_rel);
    if let Some(parent) = target_file.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&target_file, format!("pub fn {run_id}() {{}}\n")).unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            &format!("work for {run_id}"),
            "--trailer",
            &format!("Run-Id: {run_id}"),
        ],
    );
    let head_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run_id}/a1"),
        ],
    );
    git_cmd(repo, &["branch", job_branch, base_sha]);
    git_cmd(
        repo,
        &[
            "fetch",
            run_git.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run_id}/a1:refs/heads/{job_branch}"),
        ],
    );

    let hub_sid = hub_session_id.to_owned();
    let tid = ticket_id.to_owned();
    let wid = worker_id.to_owned();
    let rid = run_id.to_owned();
    let jb = job_branch.to_owned();
    let bsha = base_sha.to_owned();
    let hsha = head_sha.clone();
    let mirror_str = run_git.mirror.to_str().unwrap().to_owned();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES(?1,'Hub','hub',?2,'api','m1','now')",
                params![hub_sid, repo_str],
            )?;
            db.execute(
                "INSERT OR IGNORE INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES(?1,'Worker','worker','codex',?2,'api','gpt-5','now')",
                params![wid, repo_str],
            )?;
            db.execute(
                "INSERT OR IGNORE INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES(?1,?2,?3,'Job Ticket','{\"goal\":\"job\",\"allowed_paths\":[\"src/**\"]}','explicit_user',4,1,'active','now','now')",
                params![tid, hub_sid, repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,'codex','gpt-5',?7,?8,?9,?10,?11,?11,'done',?12,'agent','now','now')",
                params![
                    rid,
                    tid,
                    hub_sid,
                    wid,
                    format!("req-{rid}"),
                    repo_str,
                    format!("task {rid}"),
                    mirror_str,
                    jb,
                    bsha,
                    hsha,
                    attempt_id
                ],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(?1,?2,1,?3,?4,'completed','now','now')",
                params![attempt_id, rid, format!("agent/{rid}/a1"), repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(?1,?2,?3,?1,'start','completed','authorized','host','boot',?4,'now','now')",
                params![attempt_id, wid, rid, format!("tok-{attempt_id}")],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,?2,?2,1,?3,'now')",
                params![rid, attempt_id, format!("{{\"sha\":\"{hsha}\",\"tests\":null}}")],
            )?;
            Ok(())
        })
        .unwrap();

    head_sha
}

#[tokio::test]
async fn resume_hardening_refuses_mismatches_and_non_resumable_gates_via_http_and_tool() {
    let (dir, hub, _rx) = test_hub().await;
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let (repo_a, run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(&root, &hub, "lead/resume-a");
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    let review_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    struct CountingApproveReviewer(Arc<std::sync::atomic::AtomicUsize>);
    impl polyclave_hub::pr_gate::ReviewerExecutor for CountingApproveReviewer {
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
    hub.set_reviewer(Arc::new(CountingApproveReviewer(review_calls.clone())));

    // Second ticket on Project A (with NO active gate, so fall-through to admit_pr_gate would have succeeded).
    let run_a2_sha = seed_ticket_job_branch_run(SeedJobBranchRun {
        dir: &root,
        hub: &hub,
        repo: &repo_a,
        hub_session_id: "hub",
        ticket_id: "t-a2",
        worker_id: "w-a2",
        run_id: "ra0000a02",
        attempt_id: 201,
        job_branch: "lead/resume-a2",
        base_sha: &base_sha,
        file_rel: "src/a2.rs",
    });

    // Project B (separate repo, separate hub session, separate ticket).
    let repo_b_dir = root.join("repo-b");
    std::fs::create_dir_all(&repo_b_dir).unwrap();
    let repo_b = polyclave_os::canonical_real_path(&repo_b_dir).unwrap();
    git_cmd(&repo_b, &["init", "-b", "main", "--template="]);
    git_cmd(&repo_b, &["config", "core.autocrlf", "false"]);
    git_cmd(&repo_b, &["config", "core.eol", "lf"]);
    git_cmd(&repo_b, &["config", "user.name", "FixtureB"]);
    git_cmd(
        &repo_b,
        &["config", "user.email", "fixture-b@example.invalid"],
    );
    std::fs::create_dir_all(repo_b.join("src")).unwrap();
    std::fs::write(repo_b.join("src/base.rs"), "pub fn base_b() {}\n").unwrap();
    git_cmd(&repo_b, &["add", "."]);
    git_cmd(&repo_b, &["commit", "-m", "main b base"]);
    let base_b_sha = git_cmd(&repo_b, &["rev-parse", "HEAD"]);
    let _run_b_sha = seed_ticket_job_branch_run(SeedJobBranchRun {
        dir: &root,
        hub: &hub,
        repo: &repo_b,
        hub_session_id: "hub-b",
        ticket_id: "t-b",
        worker_id: "w-b",
        run_id: "rb0000b02",
        attempt_id: 202,
        job_branch: "lead/resume-b",
        base_sha: &base_b_sha,
        file_rel: "src/b.rs",
    });

    // Seed the completed independent review, not just the checks status.
    let reviewed = |gate: &polyclave_proto::PrGateDto| {
        let plan =
            polyclave_hub::pr_gate::review_plan(&repo_a, &gate.base_sha, &gate.head_sha).unwrap();
        hub.store
            .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Reviewing)
            .unwrap();
        hub.store.record_pr_review(&gate.id, polyclave_store::NewPrReview {
            coverage: Some(polyclave_hub::pr_gate::coverage(&plan, &gate.base_sha, &gate.head_sha).unwrap()),
            reviewer_vendor: Vendor::Claude,
            reviewer_model: "claude-sonnet-4-6".into(),
            reviewed_sha: gate.head_sha.clone(),
            verdict: ReviewVerdict::Approve,
            comments: "## Callers\nNone.\n## Safety constraints\nSafe.\n## Frequency claims\nOnce.\nVERDICT: APPROVE".into(),
            github_review_id: None,
        }).unwrap();
    };
    // Create gates:
    // 1. `gate_a`: job_branch in AwaitingChecks on `t-b2` / `repo_a` / `lead/resume-a`.
    let gate_a = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/resume-a".into(),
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
    reviewed(&gate_a);
    hub.store
        .set_pr_gate_status(&gate_a.id, polyclave_proto::PrGateStatus::AwaitingChecks)
        .unwrap();

    // 2. `per_run_gate`: per_run gate on `run1_id` (`t-b2`).
    let per_run_gate = hub
        .store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id: run1_id.clone(),
                repo_slug: "local/repo".into(),
                branch: format!("polyclave/{run1_id}"),
                base_sha: base_sha.clone(),
                head_sha: _c1_sha.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("off".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();

    // 3. Terminal gates (`merged_gate` and `failed_gate`) on `t-b2` / `repo_a`.
    let merged_gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/resume-merged".into(),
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
        .set_pr_gate_status(&merged_gate.id, polyclave_proto::PrGateStatus::Merged)
        .unwrap();

    let failed_gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/resume-failed".into(),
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
        .set_pr_gate_failed(&failed_gate.id, "fixture failure")
        .unwrap();

    let baseline_gates = hub.store.list_pr_gates().unwrap().len();
    let app = daemon_router(&hub);

    hub.store
        .hub_enqueue("hub", "req-resume-a", "resume gate")
        .unwrap();
    let claim_a = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim_a.id, None).unwrap();
    let scope_a = ToolScope::new(claim_a.id, "hub", "hub", &claim_a.repo);

    hub.store
        .hub_enqueue("hub-b", "req-resume-b", "resume gate b")
        .unwrap();
    let claim_b = hub
        .store
        .hub_claim("hub-b", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim_b.id, None).unwrap();
    let scope_b = ToolScope::new(claim_b.id, "hub-b", "hub", &claim_b.repo);

    let post_msg = |path: String, body: Value| {
        let app = app.clone();
        async move {
            let res = app.oneshot(authed_post(&path, body)).await.unwrap();
            let status = res.status();
            let json: Value =
                serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes())
                    .unwrap();
            (status, json["message"].as_str().unwrap_or("").to_owned())
        }
    };

    // 1. Unknown resume_gate_id -> refused (HTTP + tool), no new gate row.
    let (s, m) = post_msg("/api/pr-gates/g-unknown/run".into(), json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{m}");
    let (s, m) = post_msg(
        "/api/pr-gates/ra0000a02/run".into(),
        json!({ "resume_gate_id": "g-unknown" }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{m}");
    assert!(m.contains("unknown resume_gate_id"), "{m}");
    assert!(matches!(
        hub.call_tool(&scope_a, "run_pr_gate", json!({ "run_id": "g-unknown" }))
            .await,
        Err(Error::Refused(_))
    ));
    let err = hub
        .call_tool(
            &scope_a,
            "run_pr_gate",
            json!({ "run_id": "ra0000a02", "resume_gate_id": "g-unknown" }),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unknown resume_gate_id"), "{err}");
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), baseline_gates);

    // 2. Wrong project (repo_cwd) -> refused naming repo_cwd (HTTP + tool), no new gate row.
    let (s, m) = post_msg(
        "/api/pr-gates/rb0000b02/run".into(),
        json!({ "resume_gate_id": gate_a.id }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{m}");
    assert!(m.contains("repo_cwd"), "{m}");
    let (s, m) = post_msg(
        format!("/api/pr-gates/{}/run", gate_a.id),
        json!({ "repo_cwd": repo_b.to_str().unwrap() }),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{m}");
    assert!(m.contains("repo_cwd"), "{m}");
    let err = hub
        .call_tool(
            &scope_b,
            "run_pr_gate",
            json!({ "run_id": "rb0000b02", "resume_gate_id": gate_a.id }),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("repo_cwd"), "{err}");
    // Even with an authorized Run, the explicit resume target must stay opaque.
    let missing = hub
        .call_tool(
            &scope_b,
            "run_pr_gate",
            json!({ "run_id": "rb0000b02", "resume_gate_id": "g-unknown" }),
        )
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), missing.to_string());
    let err = hub
        .call_tool(&scope_b, "run_pr_gate", json!({ "run_id": gate_a.id }))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("repo_cwd"), "{err}");
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), baseline_gates);

    // 3. Wrong Ticket -> refused naming ticket (HTTP + tool), no new gate row.
    let (s, m) = post_msg(
        "/api/pr-gates/ra0000a02/run".into(),
        json!({ "resume_gate_id": gate_a.id }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{m}");
    assert!(m.contains("ticket"), "{m}");
    let (s, m) = post_msg(
        format!("/api/pr-gates/{}/run", gate_a.id),
        json!({ "ticket_id": "t-a2" }),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{m}");
    assert!(m.contains("ticket"), "{m}");
    let err = hub
        .call_tool(
            &scope_a,
            "run_pr_gate",
            json!({ "run_id": "ra0000a02", "resume_gate_id": gate_a.id }),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("ticket"), "{err}");
    let err = hub
        .call_tool(
            &scope_a,
            "run_pr_gate",
            json!({ "run_id": gate_a.id, "ticket_id": "t-a2" }),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("ticket"), "{err}");
    // Path target is a run id carrying valid branch/job_branch AND a foreign resume_gate_id
    // (different ticket or different project): refused, never falls through to admit_pr_gate.
    let (s, m) = post_msg(
        "/api/pr-gates/ra0000a02/run".into(),
        json!({
            "branch": "lead/resume-a2",
            "job_branch": "lead/resume-a2",
            "resume_gate_id": gate_a.id
        }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{m}");
    assert!(m.contains("ticket"), "{m}");
    let (s, m) = post_msg(
        "/api/pr-gates/rb0000b02/run".into(),
        json!({
            "branch": "lead/resume-b",
            "job_branch": "lead/resume-b",
            "resume_gate_id": gate_a.id
        }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{m}");
    assert!(m.contains("repo_cwd"), "{m}");
    assert!(hub
        .store
        .active_job_branch_gate("t-a2", "lead/resume-a2")
        .unwrap()
        .is_none());
    assert!(hub
        .store
        .active_job_branch_gate("t-b1", "lead/resume-b")
        .unwrap()
        .is_none());
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), baseline_gates);

    // 4. Per-Run gate id -> refused naming per_run (HTTP + tool), no new gate row.
    let (s, m) = post_msg(format!("/api/pr-gates/{}/run", per_run_gate.id), json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{m}");
    assert!(m.contains("per_run"), "{m}");
    let (s, m) = post_msg(
        "/api/pr-gates/ra0000a02/run".into(),
        json!({ "resume_gate_id": per_run_gate.id }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{m}");
    assert!(m.contains("per_run"), "{m}");
    let err = hub
        .call_tool(
            &scope_a,
            "run_pr_gate",
            json!({ "run_id": per_run_gate.id }),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("per_run"), "{err}");
    let err = hub
        .call_tool(
            &scope_a,
            "run_pr_gate",
            json!({ "run_id": "ra0000a02", "resume_gate_id": per_run_gate.id }),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("per_run"), "{err}");
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), baseline_gates);

    // 5. Terminal (merged / failed) gates -> refused naming status (HTTP + tool), no new gate row.
    for (term_id, label) in [(&merged_gate.id, "merged"), (&failed_gate.id, "failed")] {
        let (s, m) = post_msg(format!("/api/pr-gates/{term_id}/run"), json!({})).await;
        assert_eq!(s, StatusCode::CONFLICT, "{m}");
        assert!(m.contains(label), "{m}");
        let (s, m) = post_msg(
            format!("/api/pr-gates/{run2_id}/run"),
            json!({ "resume_gate_id": term_id, "branch": "lead/resume-a" }),
        )
        .await;
        assert_eq!(s, StatusCode::CONFLICT, "{m}");
        assert!(m.contains(label), "{m}");
        let err = hub
            .call_tool(&scope_a, "run_pr_gate", json!({ "run_id": term_id }))
            .await
            .unwrap_err();
        assert!(err.to_string().contains(label), "{err}");
        let err = hub
            .call_tool(
                &scope_a,
                "run_pr_gate",
                json!({ "run_id": run2_id, "resume_gate_id": term_id, "branch": "lead/resume-a" }),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains(label), "{err}");
    }
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), baseline_gates);

    // 5b. Direct start_or_resume_pr_gate_async checks (exercises start_pr_gate_locked directly).
    let (req_a2, deps_a2, _) = hub
        .prepare_pr_gate_run(PrGateRunInputs {
            target_id: "ra0000a02".into(),
            resume_gate_id: None,
            ticket_id: None,
            repo_cwd: None,
            hub_session_id: Some("hub".into()),
            repo_slug: None,
            branch: Some("lead/resume-a2".into()),
            job_branch: Some("lead/resume-a2".into()),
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
    let direct_wrong_ticket = hub
        .start_or_resume_pr_gate_async(&gate_a.id, deps_a2.clone(), req_a2.clone())
        .await
        .unwrap_err();
    assert!(
        direct_wrong_ticket.to_string().contains("ticket"),
        "{direct_wrong_ticket}"
    );
    let mut req_wrong_proj = req_a2.clone();
    req_wrong_proj.repo_cwd = Some(repo_b.clone());
    let direct_wrong_proj = hub
        .start_or_resume_pr_gate_async(&gate_a.id, deps_a2.clone(), req_wrong_proj)
        .await
        .unwrap_err();
    assert!(
        direct_wrong_proj.to_string().contains("repo_cwd"),
        "{direct_wrong_proj}"
    );
    let direct_unknown = hub
        .start_or_resume_pr_gate_async("g-unknown", deps_a2, req_a2)
        .await
        .unwrap_err();
    assert!(
        direct_unknown
            .to_string()
            .contains("unknown resume_gate_id"),
        "{direct_unknown}"
    );
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), baseline_gates);

    // 6. Matching id in AwaitingChecks -> resumes the same gate (HTTP + tool), no new gate row.
    let resume_http = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{}/run", gate_a.id),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(resume_http.status(), StatusCode::OK);
    let resume_http_json: Value =
        serde_json::from_slice(&resume_http.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(resume_http_json["id"], gate_a.id);
    hub.wait_pr_gate(&gate_a.id).await;
    assert_eq!(
        hub.store.pr_gate(&gate_a.id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), baseline_gates);

    // Create an AwaitingChecks gate for t-a2 and resume it through the Hub tool `run_pr_gate`.
    let gate_a2 = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: "ra0000a02".into(),
                ticket_id: "t-a2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/resume-a2".into(),
                base_branch: "main".into(),
                base_sha: base_sha.clone(),
                head_sha: run_a2_sha.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    reviewed(&gate_a2);
    hub.store
        .set_pr_gate_status(&gate_a2.id, polyclave_proto::PrGateStatus::AwaitingChecks)
        .unwrap();
    let total_with_a2 = hub.store.list_pr_gates().unwrap().len();
    let resume_tool = hub
        .call_tool(&scope_a, "run_pr_gate", json!({ "run_id": gate_a2.id }))
        .await
        .unwrap();
    assert_eq!(resume_tool["id"], gate_a2.id);
    hub.wait_pr_gate(&gate_a2.id).await;
    assert_eq!(
        hub.store.pr_gate(&gate_a2.id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), total_with_a2);
    assert_eq!(
        review_calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "resuming AwaitingChecks must not re-run review"
    );

    hub.close().await;
}

#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn local_only_job_branch_with_host_checks_enabled_skips_without_sandbox_and_approves() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingCheckRunner(Arc<AtomicUsize>);
    impl polyclave_hub::pr_gate::HostCheckRunner for CountingCheckRunner {
        fn commands_for_range(
            &self,
            _touched_files: &[String],
        ) -> Vec<polyclave_hub::pr_gate::HostCheckCommand> {
            vec![polyclave_hub::pr_gate::HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            }]
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a FsPath,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a polyclave_hub::pr_gate::HostCheckCommand,
        ) -> polyclave_hub::scm::BoxFuture<
            'a,
            Result<polyclave_hub::pr_gate::HostCheckOutcome, polyclave_hub::Error>,
        > {
            self.0.fetch_add(1, Ordering::SeqCst);
            let command = cmd.display_command();
            Box::pin(async move {
                Ok(polyclave_hub::pr_gate::HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    let (dir, hub, _rx) = test_hub().await;
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let (repo, _run1_id, run2_id, _base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(&root, &hub, "lead/no-sandbox-http");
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
    let check_calls = Arc::new(AtomicUsize::new(0));
    hub.set_check_runner(Arc::new(CountingCheckRunner(check_calls.clone())));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/no-sandbox-http" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    assert_eq!(check_calls.load(Ordering::SeqCst), 0);
    let get_res = app
        .clone()
        .oneshot(authed_get(&format!("/api/pr-gates/{gate_id}")))
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let awaiting_json: Value =
        serde_json::from_slice(&get_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(awaiting_json["status"], "awaiting_human_approval");
    assert_eq!(
        awaiting_json["status_detail"],
        "host checks not run: no sandbox on this platform"
    );
    assert!(awaiting_json["host_checks"]
        .as_array()
        .is_some_and(Vec::is_empty));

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

#[tokio::test]
async fn approve_local_job_branch_uses_skipped_flag_not_output_prefix() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/skipped-flag-approve");

    // Seed an awaiting_human_approval gate whose ONLY host check ran (skipped=false)
    // and produced output starting with "skipped:".
    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/skipped-flag-approve".into(),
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
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: c2_sha.clone(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: "## Callers\nNone.\n\n## Safety constraints\nSafe.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub.store
        .record_pr_gate_check(
            &gate.id,
            polyclave_store::NewPrGateCheck {
                checked_sha: c2_sha.clone(),
                command: "cargo clippy --locked --workspace --all-targets -- -D warnings".into(),
                exit_status: 0,
                output: "skipped: 0 warnings in external macro expansion".into(),
                passed: true,
                skipped: false,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate.id, &c2_sha).unwrap();

    let app = daemon_router(&hub);
    let approve_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{}/approve", gate.id),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);
    let merged: Value =
        serde_json::from_slice(&approve_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(merged["status"], "merged");
    let detail = merged["status_detail"].as_str().unwrap_or("");
    assert!(
        !detail.contains("host checks not run"),
        "a real check whose output starts with 'skipped:' must still count as run: {detail}"
    );
    assert_eq!(
        detail,
        format!("merged lead/skipped-flag-approve into main at {c2_sha}")
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c2_sha);

    hub.close().await;

    // Conversely, a gate with only `skipped: true` checks reports "(host checks not run)" on approval.
    let (dir2, hub2, _rx2) = test_hub().await;
    let (_repo2, _run1_id2, run2_id2, base_sha2, _c1_sha2, c2_sha2) =
        setup_two_run_job_branch_fixture(dir2.path(), &hub2, "lead/only-skips-approve");
    let gate_only_skips = hub2
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id2.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/only-skips-approve".into(),
                base_branch: "main".into(),
                base_sha: base_sha2,
                head_sha: c2_sha2.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    hub2.store
        .record_pr_review(
            &gate_only_skips.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: c2_sha2.clone(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: "## Callers\nNone.\n\n## Safety constraints\nSafe.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub2.store
        .record_pr_gate_check(
            &gate_only_skips.id,
            polyclave_store::NewPrGateCheck {
                checked_sha: c2_sha2.clone(),
                command: "cargo test --locked --workspace".into(),
                exit_status: 0,
                output: "all ok".into(),
                passed: true,
                skipped: true,
            },
        )
        .unwrap();
    hub2.store
        .set_pr_gate_status(&gate_only_skips.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub2.store
        .await_human_approval(&gate_only_skips.id, &c2_sha2)
        .unwrap();
    let app2 = daemon_router(&hub2);
    let approve_skips_res = app2
        .oneshot(authed_post(
            &format!("/api/pr-gates/{}/approve", gate_only_skips.id),
            json!({ "expected_sha": c2_sha2, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_skips_res.status(), StatusCode::OK);
    let merged_skips: Value = serde_json::from_slice(
        &approve_skips_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(merged_skips["status"], "merged");
    assert_eq!(
        merged_skips["status_detail"],
        format!("merged lead/only-skips-approve into main at {c2_sha2} (host checks not run)")
    );

    hub2.close().await;
}

#[tokio::test]
async fn local_job_branch_approval_deletes_merged_run_branches_and_keeps_unmerged_and_checked_out()
{
    let (dir, hub, _rx) = test_hub().await;
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let (repo, run1_id, run2_id, base_sha, c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(&root, &hub, "lead/cleanup-e2e");

    let mirror_str: String = hub
        .store
        .read({
            let r1 = run1_id.clone();
            move |db| {
                Ok(
                    db.query_row("SELECT mirror_remote FROM runs WHERE id=?1", [&r1], |r| {
                        r.get(0)
                    })?,
                )
            }
        })
        .unwrap();
    let mirror = PathBuf::from(&mirror_str);

    // Create polyclave/<run1_id> and polyclave/<run2_id> in the project repo.
    git_cmd(
        &repo,
        &[
            "fetch",
            &mirror_str,
            &format!("refs/heads/agent/{run1_id}/a1:refs/heads/polyclave/{run1_id}"),
        ],
    );
    git_cmd(
        &repo,
        &[
            "fetch",
            &mirror_str,
            &format!("refs/heads/agent/{run2_id}/a1:refs/heads/polyclave/{run2_id}"),
        ],
    );

    // Check out polyclave/<run2_id> in a second worktree; it must survive the merge.
    let wt_run2 = root.join("wt-run2");
    git_cmd(
        &repo,
        &[
            "worktree",
            "add",
            wt_run2.to_str().unwrap(),
            &format!("polyclave/{run2_id}"),
        ],
    );

    // Create a third unmerged done Run on the same ticket `t-b2`.
    let run3_id = "rb0000003".to_owned();
    let work3 = root.join("work-b2-r3");
    git_cmd(
        &root,
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work3.to_str().unwrap(),
        ],
    );
    git_cmd(&work3, &["config", "core.autocrlf", "false"]);
    git_cmd(&work3, &["config", "core.eol", "lf"]);
    git_cmd(&work3, &["config", "user.name", "Worker"]);
    git_cmd(&work3, &["config", "user.email", "worker@example.invalid"]);
    git_cmd(&work3, &["checkout", &base_sha]);
    std::fs::write(work3.join("src/three.rs"), "pub fn three() -> i32 { 3 }\n").unwrap();
    git_cmd(&work3, &["add", "."]);
    git_cmd(
        &work3,
        &[
            "commit",
            "-m",
            "task 3 unmerged",
            "--trailer",
            &format!("Run-Id: {run3_id}"),
        ],
    );
    let c3_sha = git_cmd(&work3, &["rev-parse", "HEAD"]);
    git_cmd(
        &work3,
        &[
            "push",
            &mirror_str,
            &format!("HEAD:refs/heads/agent/{run3_id}/a1"),
        ],
    );
    git_cmd(
        &work3,
        &[
            "push",
            repo.to_str().unwrap(),
            &format!("HEAD:refs/heads/polyclave/{run3_id}"),
        ],
    );
    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_db = mirror_str.clone();
    let r3_db = run3_id.clone();
    let b_db = base_sha.clone();
    let c3_db = c3_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-b2-3','Worker3','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,'t-b2','hub','w-b2-3','req-b2-3',?2,'codex','gpt-5','task 3',?3,'main',?4,?5,?5,'done',83,'agent','now','now')",
                params![r3_db, repo_str, mirror_db, b_db, c3_db],
            )?;
            Ok(())
        })
        .unwrap();

    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/cleanup-e2e".into(),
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
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: c2_sha.clone(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: "## Callers\nOk.\n\n## Safety constraints\nOk.\n\n## Frequency claims\nOk.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate.id, &c2_sha).unwrap();

    let app = daemon_router(&hub);
    let approve_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{}/approve", gate.id),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);
    let merged: Value =
        serde_json::from_slice(&approve_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(merged["status"], "merged");
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c2_sha);
    let _ = c1_sha;

    let git_bin = polyclave_os::resolve_cli_binary(FsPath::new("git")).unwrap();
    let has_ref = |dir: &FsPath, full_ref: &str| {
        std::process::Command::new(&git_bin)
            .args([
                "-C",
                dir.to_str().unwrap(),
                "show-ref",
                "--verify",
                "--quiet",
                full_ref,
            ])
            .status()
            .unwrap()
            .success()
    };

    // Merged Run 1 branch and mirror ref disappear.
    assert!(!has_ref(&repo, &format!("refs/heads/polyclave/{run1_id}")));
    assert!(!has_ref(&mirror, &format!("refs/heads/agent/{run1_id}/a1")));

    // Checked-out Run 2 branch and mirror ref survive.
    assert!(has_ref(&repo, &format!("refs/heads/polyclave/{run2_id}")));
    assert!(has_ref(&mirror, &format!("refs/heads/agent/{run2_id}/a1")));

    // Unmerged Run 3 branch and mirror ref survive.
    assert!(has_ref(&repo, &format!("refs/heads/polyclave/{run3_id}")));
    assert!(has_ref(&mirror, &format!("refs/heads/agent/{run3_id}/a1")));

    // Recorded merge cleanup report is exposed via GET /api/maintenance/branch-cleanup.
    let maint_res = app
        .oneshot(authed_get("/api/maintenance/branch-cleanup"))
        .await
        .unwrap();
    assert_eq!(maint_res.status(), StatusCode::OK);
    let maint_body: Value =
        serde_json::from_slice(&maint_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let merge_entry = maint_body["merges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["gate_id"] == gate.id)
        .unwrap();
    let deleted = merge_entry["report"]["deleted"].as_array().unwrap();
    assert!(deleted
        .iter()
        .any(|d| d["run_id"] == run1_id && d["repo_kind"] == "project"));
    assert!(deleted
        .iter()
        .any(|d| d["run_id"] == run1_id && d["repo_kind"] == "mirror"));
    let kept = merge_entry["report"]["kept"].as_array().unwrap();
    assert!(kept
        .iter()
        .any(|k| k["run_id"] == run2_id
            && k["reason"].as_str().is_some_and(|r| r.contains("worktree"))));
    assert!(kept
        .iter()
        .any(|k| k["run_id"] == run3_id && k["reason"] == "unmerged (done)"));

    git_cmd(
        &repo,
        &["worktree", "remove", "--force", wt_run2.to_str().unwrap()],
    );
    hub.close().await;
}

#[tokio::test]
async fn local_job_branch_approval_prunes_mirror_refs_bases_and_keeps_unmerged_and_checked_out() {
    let (dir, hub, _rx) = test_hub().await;
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let (repo, run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(&root, &hub, "lead/cleanup-bases-e2e");

    let mirror_str: String = hub
        .store
        .read({
            let r1 = run1_id.clone();
            move |db| {
                Ok(
                    db.query_row("SELECT mirror_remote FROM runs WHERE id=?1", [&r1], |r| {
                        r.get(0)
                    })?,
                )
            }
        })
        .unwrap();
    let mirror = PathBuf::from(&mirror_str);

    // Create polyclave/<run1_id> and polyclave/<run2_id> in the project repo, and refs/bases/<runId> in mirror.
    git_cmd(
        &repo,
        &[
            "fetch",
            &mirror_str,
            &format!("refs/heads/agent/{run1_id}/a1:refs/heads/polyclave/{run1_id}"),
        ],
    );
    git_cmd(
        &repo,
        &[
            "fetch",
            &mirror_str,
            &format!("refs/heads/agent/{run2_id}/a1:refs/heads/polyclave/{run2_id}"),
        ],
    );
    git_cmd(
        &mirror,
        &["update-ref", &format!("refs/bases/{run1_id}"), &base_sha],
    );
    git_cmd(
        &mirror,
        &["update-ref", &format!("refs/bases/{run2_id}"), &base_sha],
    );

    // Check out polyclave/<run2_id> in a second worktree; its refs/bases must survive.
    let wt_run2 = root.join("wt-bases-run2");
    git_cmd(
        &repo,
        &[
            "worktree",
            "add",
            wt_run2.to_str().unwrap(),
            &format!("polyclave/{run2_id}"),
        ],
    );

    // Create a third unmerged done Run on the same ticket `t-b2` with refs/bases/<run3_id>.
    let run3_id = "rbases003".to_owned();
    let work3 = root.join("work-bases-r3");
    git_cmd(
        &root,
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work3.to_str().unwrap(),
        ],
    );
    git_cmd(&work3, &["config", "core.autocrlf", "false"]);
    git_cmd(&work3, &["config", "core.eol", "lf"]);
    git_cmd(&work3, &["config", "user.name", "Worker"]);
    git_cmd(&work3, &["config", "user.email", "worker@example.invalid"]);
    git_cmd(&work3, &["checkout", &base_sha]);
    std::fs::write(work3.join("src/three.rs"), "pub fn three() -> i32 { 3 }\n").unwrap();
    git_cmd(&work3, &["add", "."]);
    git_cmd(
        &work3,
        &[
            "commit",
            "-m",
            "task 3 unmerged",
            "--trailer",
            &format!("Run-Id: {run3_id}"),
        ],
    );
    let c3_sha = git_cmd(&work3, &["rev-parse", "HEAD"]);
    git_cmd(
        &work3,
        &[
            "push",
            &mirror_str,
            &format!("HEAD:refs/heads/agent/{run3_id}/a1"),
        ],
    );
    git_cmd(
        &work3,
        &[
            "push",
            repo.to_str().unwrap(),
            &format!("HEAD:refs/heads/polyclave/{run3_id}"),
        ],
    );
    git_cmd(
        &mirror,
        &["update-ref", &format!("refs/bases/{run3_id}"), &base_sha],
    );
    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_db = mirror_str.clone();
    let r3_db = run3_id.clone();
    let b_db = base_sha.clone();
    let c3_db = c3_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-b2-3b','Worker3','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,'t-b2','hub','w-b2-3b','req-b2-3b',?2,'codex','gpt-5','task 3',?3,'main',?4,?5,?5,'done',84,'agent','now','now')",
                params![r3_db, repo_str, mirror_db, b_db, c3_db],
            )?;
            Ok(())
        })
        .unwrap();

    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/cleanup-bases-e2e".into(),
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
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: c2_sha.clone(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: "## Callers\nOk.\n\n## Safety constraints\nOk.\n\n## Frequency claims\nOk.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate.id, &c2_sha).unwrap();

    let app = daemon_router(&hub);
    let approve_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{}/approve", gate.id),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);

    let git_bin = polyclave_os::resolve_cli_binary(FsPath::new("git")).unwrap();
    let has_ref = |dir: &FsPath, full_ref: &str| {
        std::process::Command::new(&git_bin)
            .args([
                "-C",
                dir.to_str().unwrap(),
                "show-ref",
                "--verify",
                "--quiet",
                full_ref,
            ])
            .status()
            .unwrap()
            .success()
    };

    // Merged Run 1 branch, agent ref, and refs/bases disappear.
    assert!(!has_ref(&repo, &format!("refs/heads/polyclave/{run1_id}")));
    assert!(!has_ref(&mirror, &format!("refs/heads/agent/{run1_id}/a1")));
    assert!(!has_ref(&mirror, &format!("refs/bases/{run1_id}")));

    // Checked-out Run 2 refs/bases survives.
    assert!(has_ref(&repo, &format!("refs/heads/polyclave/{run2_id}")));
    assert!(has_ref(&mirror, &format!("refs/bases/{run2_id}")));

    // Unmerged Run 3 refs/bases survives.
    assert!(has_ref(&repo, &format!("refs/heads/polyclave/{run3_id}")));
    assert!(has_ref(&mirror, &format!("refs/bases/{run3_id}")));

    let maint_res = app
        .oneshot(authed_get("/api/maintenance/branch-cleanup"))
        .await
        .unwrap();
    assert_eq!(maint_res.status(), StatusCode::OK);
    let maint_body: Value =
        serde_json::from_slice(&maint_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let merge_entry = maint_body["merges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["gate_id"] == gate.id)
        .unwrap();
    let deleted = merge_entry["report"]["deleted"].as_array().unwrap();
    assert!(deleted.iter().any(|d| {
        d["run_id"] == run1_id
            && d["repo_kind"] == "mirror"
            && d["ref_name"] == format!("refs/bases/{run1_id}")
    }));
    let kept = merge_entry["report"]["kept"].as_array().unwrap();
    assert!(kept.iter().any(|k| {
        k["run_id"] == run2_id
            && k["ref_name"] == format!("refs/bases/{run2_id}")
            && k["reason"].as_str().is_some_and(|r| r.contains("worktree"))
    }));
    assert!(kept.iter().any(|k| {
        k["run_id"] == run3_id
            && k["ref_name"] == format!("refs/bases/{run3_id}")
            && k["reason"] == "unmerged (done)"
    }));

    git_cmd(
        &repo,
        &["worktree", "remove", "--force", wt_run2.to_str().unwrap()],
    );
    hub.close().await;
}

async fn settlement_fixture(dir: &FsPath, hub: &Hub) -> (PathBuf, String, String) {
    let branch = "lead/restart";
    let (repo, _, run_id, _, _, head) = setup_two_run_job_branch_fixture(dir, hub, branch);
    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), false)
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
    let response = daemon_router(hub)
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({"branch": branch}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let gate: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let id = gate["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&id).await;
    assert_eq!(
        hub.store.pr_gate(&id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    (repo, id, head)
}

fn settlement_sql(hub: &Hub, sql: &'static str) {
    hub.store
        .write(move |db| {
            db.execute_batch(sql)?;
            Ok(())
        })
        .unwrap();
}

fn settlement_counts(hub: &Hub) -> (String, i64, i64, i64) {
    hub.store.read(|db| {
        Ok(db.query_row(
            "SELECT status,
                 (SELECT count(*) FROM messages WHERE source='host' AND text LIKE 'Ticket t-b2 closed:%'),
                 (SELECT count(*) FROM messages WHERE source='host' AND text LIKE 'PR gate % approved locally:%'),
                 (SELECT count(*) FROM merge_branch_cleanups)
             FROM tickets WHERE id='t-b2'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?)
    }).unwrap()
}

#[tokio::test]
async fn settlement_recovers_committed_git_without_remerging_and_holds_drift() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, id, head) = settlement_fixture(dir.path(), &hub).await;
    settlement_sql(
        &hub,
        "CREATE TRIGGER gap BEFORE UPDATE OF status ON pr_gates
        WHEN NEW.status='merged' BEGIN SELECT RAISE(ABORT, 'git-before-db'); END;",
    );
    assert!(hub
        .approve_pr_gate(&id, &head, Some("hub".into()))
        .await
        .is_err());
    assert_eq!(git_cmd(&repo, &["rev-parse", "main"]), head);
    assert_eq!(
        hub.store.pr_gate(&id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    settlement_sql(&hub, "DROP TRIGGER gap");
    // Missing evidence for exactly the approved job branch is not permission to
    // recreate it, close a ticket, or clean anything, even with main at HEAD.
    git_cmd(&repo, &["branch", "-m", "lead/restart", "lead/moved"]);
    hub.recover_job_branch_gates().await;
    assert_eq!(settlement_counts(&hub), ("active".to_owned(), 0, 0, 0));
    git_cmd(&repo, &["branch", "-m", "lead/moved", "lead/restart"]);
    let before = git_cmd(&repo, &["reflog", "show", "main"]);
    hub.recover_job_branch_gates().await;
    let merged = hub.store.pr_gate(&id).unwrap();
    assert_eq!(merged.status, polyclave_proto::PrGateStatus::Merged);
    assert_eq!(merged.merged_sha.as_deref(), Some(head.as_str()));
    assert_eq!(settlement_counts(&hub), ("done".to_owned(), 1, 1, 1));
    hub.recover_job_branch_gates().await;
    assert_eq!(git_cmd(&repo, &["reflog", "show", "main"]), before);
    assert_eq!(settlement_counts(&hub), ("done".to_owned(), 1, 1, 1));
    hub.close().await;
}

#[tokio::test]
async fn settlement_resumes_only_unfinished_steps_after_merge() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, id, head) = settlement_fixture(dir.path(), &hub).await;
    settlement_sql(
        &hub,
        "CREATE TRIGGER gap BEFORE UPDATE OF status ON tickets
        WHEN NEW.status='done' BEGIN SELECT RAISE(ABORT, 'ticket'); END;",
    );
    assert!(hub
        .approve_pr_gate(&id, &head, Some("hub".into()))
        .await
        .is_err());
    assert_eq!(
        hub.store.pr_gate(&id).unwrap().status,
        polyclave_proto::PrGateStatus::Merged
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "main"]), head);
    assert_eq!(settlement_counts(&hub), ("active".to_owned(), 0, 0, 0));
    settlement_sql(&hub, "DROP TRIGGER gap;
        CREATE TRIGGER gap BEFORE INSERT ON messages WHEN NEW.text LIKE 'PR gate % approved locally:%'
        BEGIN SELECT RAISE(ABORT, 'notice'); END;");
    hub.recover_job_branch_gates().await;
    assert_eq!(settlement_counts(&hub), ("done".to_owned(), 1, 0, 0));
    settlement_sql(&hub, "DROP TRIGGER gap;
        CREATE TRIGGER gap BEFORE INSERT ON merge_branch_cleanups BEGIN SELECT RAISE(ABORT, 'cleanup'); END;");
    hub.recover_job_branch_gates().await;
    assert_eq!(settlement_counts(&hub), ("done".to_owned(), 1, 1, 0));
    settlement_sql(&hub, "DROP TRIGGER gap");
    hub.recover_job_branch_gates().await;
    assert_eq!(settlement_counts(&hub), ("done".to_owned(), 1, 1, 1));
    hub.close().await;
}

#[tokio::test]
async fn ticket_close_accepts_local_job_branch_fast_forward_after_rework_via_http_and_tool() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "rework-close", "request")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let app = daemon_router(&hub);

    for (ticket_id, via_http) in [("t-rework-http", true), ("t-rework-tool", false)] {
        insert_ticket(&hub.store, ticket_id, "hub", &claim.repo, 4, "active");
        let repo = claim.repo.clone();
        let tid = ticket_id.to_owned();
        let r_init = format!("{ticket_id}-init");
        let r_fix = format!("{ticket_id}-fix");
        let w_init = format!("w-{ticket_id}-1");
        let w_fix = format!("w-{ticket_id}-2");
        hub.store
            .write(move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,'W1','worker',?2,'api','gpt-5','now'),
                           (?3,'W2','worker',?2,'api','gpt-5','now')",
                    params![w_init, repo, w_fix],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                     VALUES(?1,?2,'hub',?3,?4,?5,'codex','initial','mirror','main','base0','sha1','done','agent','now','now'),
                           (?6,?2,'hub',?7,?8,?5,'codex','rework','mirror',?9,'sha1','sha2','done','agent','now','now')",
                    params![
                        r_init,
                        tid,
                        w_init,
                        format!("req-{tid}-1"),
                        repo,
                        r_fix,
                        w_fix,
                        format!("req-{tid}-2"),
                        format!("lead/{tid}")
                    ],
                )?;
                Ok(())
            })
            .unwrap();

        let gate = hub
            .store
            .create_job_branch_pr_gate(
                polyclave_store::NewJobBranchPrGate {
                    run_id: format!("{ticket_id}-init"),
                    ticket_id: ticket_id.into(),
                    repo_slug: "local/repo".into(),
                    job_branch: format!("lead/{ticket_id}"),
                    base_branch: "main".into(),
                    base_sha: "base0".into(),
                    head_sha: "sha1".into(),
                    touched_paths: vec![],
                },
                None,
                Some(polyclave_proto::ScmPolicy::LocalOnly),
                None,
            )
            .unwrap();
        hub.store.set_pr_head(&gate.id, "sha2").unwrap();
        hub.store
            .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
            .unwrap();
        hub.store.await_human_approval(&gate.id, "sha2").unwrap();
        hub.store
            .record_local_job_branch_merged(
                &gate.id,
                "sha2",
                "sha2",
                "Fast-forwarded reworked job branch onto main",
            )
            .unwrap();

        let renamed = hub
            .tool(
                &scope,
                "create_or_update_ticket",
                json!({ "ticket_id": ticket_id, "title": "Reworked title" }),
            )
            .unwrap();
        assert_eq!(renamed["title"], "Reworked title");
        assert_eq!(renamed["status"], "active");

        if via_http {
            let response = app
                .clone()
                .oneshot(authed_post(
                    &format!("/api/tickets/{ticket_id}/close"),
                    json!({ "status": "done" }),
                ))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        } else {
            let closed = hub
                .tool(
                    &scope,
                    "create_or_update_ticket",
                    json!({ "ticket_id": ticket_id, "status": "done" }),
                )
                .unwrap();
            assert_eq!(closed["status"], "done");
        }
        assert_eq!(
            hub.store.hub_ticket_mandate(ticket_id).unwrap().0.status,
            "done"
        );
    }

    hub.close().await;
}

#[tokio::test]
async fn ticket_close_refuses_designated_merger_anomaly_via_http_and_tool() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "anomaly-close", "request")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    insert_ticket(&hub.store, "t-anomaly", "hub", &claim.repo, 2, "active");
    let repo = claim.repo.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-anom','Worker','worker',?1,'api','gpt-5','now')",
                [&repo],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                 VALUES('r-anom','t-anomaly','hub','w-anom','req-anom',?1,'codex','work','mirror','main','base0','sha1','done','agent','now','now')",
                [&repo],
            )?;
            Ok(())
        })
        .unwrap();

    let gate = hub
        .store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id: "r-anom".into(),
                repo_slug: "org/repo".into(),
                branch: "feature/anom".into(),
                base_sha: "base0".into(),
                head_sha: "sha1".into(),
                touched_paths: vec![],
            },
            None,
            Some(polyclave_proto::ScmPolicy::DesignatedMerger),
            Some("designated-bot".into()),
        )
        .unwrap();
    hub.store
        .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate.id, "sha1").unwrap();
    let awaiting = hub.store.approve_pr_gate(&gate.id, "sha1").unwrap();
    hub.store.record_merger_comment(&gate.id, "sha1").unwrap();
    let (merged, anomaly) = hub
        .store
        .record_remote_merge(&awaiting, "sha1", Some("impostor"))
        .unwrap();
    assert_eq!(merged.status, polyclave_proto::PrGateStatus::Merged);
    assert_eq!(anomaly, Some("designated merger does not match"));

    let response = daemon_router(&hub)
        .oneshot(authed_post(
            "/api/tickets/t-anomaly/close",
            json!({ "status": "done" }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);

    assert!(hub
        .tool(
            &scope,
            "create_or_update_ticket",
            json!({ "ticket_id": "t-anomaly", "status": "done", "title": "should not save" }),
        )
        .is_err());

    let renamed = hub
        .tool(
            &scope,
            "create_or_update_ticket",
            json!({ "ticket_id": "t-anomaly", "title": "Renamed only" }),
        )
        .unwrap();
    assert_eq!(renamed["title"], "Renamed only");
    assert_eq!(renamed["status"], "active");
    assert_eq!(
        hub.store.hub_ticket_mandate("t-anomaly").unwrap().0.status,
        "active"
    );

    hub.close().await;
}

#[tokio::test]
async fn restart_with_newly_required_reviewer_seat_stops_without_model_run() {
    let (dir, hub, _rx) = test_hub().await;
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let (repo_a, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(&root, &hub, "lead/new-seat");

    let seat = |vendor: Vendor, model: &str| RolePresetDto {
        role: AgentRole::Reviewer,
        vendor,
        model: Some(model.to_owned()),
        reasoning_effort: None,
        updated_at: String::new(),
    };
    hub.store
        .set_review_policy(
            ReviewMode::TokenSaverBlind,
            vec![seat(Vendor::Claude, "claude-sonnet-4-6")],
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
                job_branch: "lead/new-seat".into(),
                base_branch: "main".into(),
                base_sha: base_sha.clone(),
                head_sha: c2_sha.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("token_saver_blind".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    let plan =
        polyclave_hub::pr_gate::review_plan(&repo_a, &gate.base_sha, &gate.head_sha).unwrap();
    let proof = polyclave_hub::pr_gate::coverage(&plan, &gate.base_sha, &gate.head_sha).unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Reviewing)
        .unwrap();
    hub.store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: Some(proof),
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

    // Add a second required reviewer seat under the same mode before restart.
    hub.store
        .set_review_policy(
            ReviewMode::TokenSaverBlind,
            vec![
                seat(Vendor::Claude, "claude-sonnet-4-6"),
                seat(Vendor::Agy, "gemini-4-hydrogen-medium"),
            ],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    struct NeverCalledReviewer;
    impl ReviewerExecutor for NeverCalledReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> HubResult<()> {
            panic!("restart must compare receipts offline without checking reviewer availability")
        }
        fn run_review<'a>(
            &'a self,
            _req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, HubResult<ReviewOutcome>> {
            panic!("restart must never re-run a model review automatically")
        }
    }
    hub.set_reviewer(Arc::new(NeverCalledReviewer));
    let runs_before = hub.runs.list().unwrap().len();

    hub.recover_job_branch_gates().await;
    hub.wait_pr_gate(&gate.id).await;

    let settled = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(settled.status, polyclave_proto::PrGateStatus::Escalated);
    let detail = settled.status_detail.as_deref().unwrap_or("");
    assert!(detail.contains("required reviewer seat"), "{detail}");
    assert_eq!(hub.runs.list().unwrap().len(), runs_before);
    assert!(settled.host_checks.is_empty());
    assert!(hub
        .store
        .hub_messages("hub")
        .unwrap()
        .iter()
        .any(|m| m.text.contains("required reviewer seat")));

    hub.close().await;
}

fn init_real_git_repo(repo: &std::path::Path) -> String {
    git_cmd(repo, &["init", "-b", "main"]);
    git_cmd(repo, &["config", "user.name", "Test User"]);
    git_cmd(repo, &["config", "user.email", "test@example.invalid"]);
    git_cmd(repo, &["add", "."]);
    git_cmd(repo, &["commit", "-m", "base"]);
    git_cmd(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

#[tokio::test]
async fn lead_merge_settlement_closes_hand_merged_lead_branch_through_http_and_refuses_invalid_ancestry(
) {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Create a lead branch with two Worker result commits, then fast-forward main.
    git_cmd(&repo, &["checkout", "-b", "lead/a-ticket-close"]);
    std::fs::write(repo.join("one.txt"), "one\n").unwrap();
    git_cmd(&repo, &["add", "one.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit 1"]);
    let c1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    std::fs::write(repo.join("two.txt"), "two\n").unwrap();
    git_cmd(&repo, &["add", "two.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit 2"]);
    let c2_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    // Create an unmerged side branch commit not in main.
    git_cmd(&repo, &["checkout", "-b", "side/unmerged", &base_sha]);
    std::fs::write(repo.join("side.txt"), "side\n").unwrap();
    git_cmd(&repo, &["add", "side.txt"]);
    git_cmd(&repo, &["commit", "-m", "unmerged side commit"]);
    let unmerged_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    // Fast-forward main to c2_sha.
    git_cmd(&repo, &["checkout", "main"]);
    git_cmd(&repo, &["merge", "--ff-only", "lead/a-ticket-close"]);
    assert_eq!(git_cmd(&repo, &["rev-parse", "main"]).trim(), c2_sha);

    let ticket_id = "t-hand-merge";
    insert_ticket(&hub.store, ticket_id, "hub", &repo_str, 4, "active");
    let c1_db = c1_sha.clone();
    let c2_db = c2_sha.clone();
    let base_db = base_sha.clone();
    let repo_db = repo_str.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-hm-1','W1','worker',?1,'api','m1','now'),
                       ('w-hm-2','W2','worker',?1,'api','m1','now'),
                       ('w-hm-3','W3','worker',?1,'api','m1','now'),
                       ('w-hm-4','W4','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                 VALUES('r-hm-1',?1,'hub','w-hm-1','req-hm-1',?2,'agy','task1','mirror','main',?3,?4,'done','agent',NULL,0,'2026-12-17T00:00:01Z','2026-12-17T00:00:01Z'),
                       ('r-hm-2',?1,'hub','w-hm-2','req-hm-2',?2,'agy','task2','mirror','lead/a-ticket-close',?4,?5,'done','user','accept',0,'2026-12-17T00:00:02Z','2026-12-17T00:00:02Z'),
                       ('r-hm-fail',?1,'hub','w-hm-3','req-hm-3',?2,'agy','task3','mirror','main',?3,NULL,'failed','user','confirm_failed',0,'2026-12-17T00:00:03Z','2026-12-17T00:00:03Z'),
                       ('r-hm-rev',?1,'hub','w-hm-4','req-hm-4',?2,'mcode','review','mirror','main',?3,NULL,'done','agent',NULL,1,'2026-12-17T00:00:04Z','2026-12-17T00:00:04Z')",
                params![ticket_id, repo_db, base_db, c1_db, c2_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);
    let settle_uri = format!("/api/tickets/{ticket_id}/settle-lead-merge");
    let close_uri = format!("/api/tickets/{ticket_id}/close");

    // 1. A merged SHA not in main is refused.
    let not_in_main = app
        .clone()
        .oneshot(authed_post(
            &settle_uri,
            json!({ "merged_sha": unmerged_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(not_in_main.status(), StatusCode::CONFLICT);

    // 2. A merged SHA in main where a result commit is not an ancestor is refused.
    let not_ancestor = app
        .clone()
        .oneshot(authed_post(
            &settle_uri,
            json!({ "merged_sha": base_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(not_ancestor.status(), StatusCode::CONFLICT);

    // 3. Before verified settlement, normal close is refused.
    let pre_close = app
        .clone()
        .oneshot(authed_post(&close_uri, json!({ "status": "done" })))
        .await
        .unwrap();
    assert_eq!(pre_close.status(), StatusCode::CONFLICT);

    // 4. Verified settlement succeeds and persists evidence.
    let settled = app
        .clone()
        .oneshot(authed_post(
            &settle_uri,
            json!({ "merged_sha": c2_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(settled.status(), StatusCode::OK);
    let body = axum::body::to_bytes(settled.into_body(), usize::MAX)
        .await
        .unwrap();
    let settled_json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(settled_json["ticket_id"], ticket_id);
    assert_eq!(settled_json["merged_sha"], c2_sha);
    assert_eq!(settled_json["merger"], "merge-reviewer");
    assert_eq!(settled_json["runs"].as_array().unwrap().len(), 2);
    assert!(hub
        .store
        .lead_merge_settlement(ticket_id)
        .unwrap()
        .is_some());

    // 5. Idempotent for the same evidence, conflicting for different evidence.
    let repeat = app
        .clone()
        .oneshot(authed_post(
            &settle_uri,
            json!({ "merged_sha": c2_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(repeat.status(), StatusCode::OK);

    let conflict = app
        .clone()
        .oneshot(authed_post(
            &settle_uri,
            json!({ "merged_sha": c2_sha, "merger": "other-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);

    // 6. Normal close succeeds and marks the ticket done.
    let closed = app
        .oneshot(authed_post(&close_uri, json!({ "status": "done" })))
        .await
        .unwrap();
    assert_eq!(closed.status(), StatusCode::OK);
    assert_eq!(
        hub.store.hub_ticket_mandate(ticket_id).unwrap().0.status,
        "done"
    );

    hub.close().await;
}

#[tokio::test]
async fn lead_merge_settlement_still_blocks_pending_unresolved_and_merger_anomaly() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    git_cmd(&repo, &["checkout", "-b", "lead/t-block"]);
    std::fs::write(repo.join("work.txt"), "work\n").unwrap();
    git_cmd(&repo, &["add", "work.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit"]);
    let c1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    git_cmd(&repo, &["checkout", "main"]);
    git_cmd(&repo, &["merge", "--ff-only", "lead/t-block"]);

    // Case A: unresolved failed run, then pending run, still block close after settlement.
    insert_ticket(&hub.store, "t-block-run", "hub", &repo_str, 4, "active");
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let c1_db = c1_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-br-1','W1','worker',?1,'api','m1','now'),
                       ('w-br-2','W2','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                 VALUES('r-br-1','t-block-run','hub','w-br-1','req-br-1',?1,'agy','done-work','mirror','main',?2,?3,'done','agent','now','now'),
                       ('r-br-2','t-block-run','hub','w-br-2','req-br-2',?1,'agy','unresolved','mirror','main',?2,NULL,'failed',NULL,'now','now')",
                params![repo_db, base_db, c1_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);
    let settle_a = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-block-run/settle-lead-merge",
            json!({ "merged_sha": c1_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(settle_a.status(), StatusCode::OK);

    let close_unresolved = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-block-run/close",
            json!({ "status": "done" }),
        ))
        .await
        .unwrap();
    assert_eq!(close_unresolved.status(), StatusCode::CONFLICT);

    hub.store
        .write(|db| {
            db.execute("UPDATE runs SET status='pending' WHERE id='r-br-2'", [])?;
            Ok(())
        })
        .unwrap();
    let close_pending = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-block-run/close",
            json!({ "status": "done" }),
        ))
        .await
        .unwrap();
    assert_eq!(close_pending.status(), StatusCode::CONFLICT);

    // Case B: a gate with merger_anomaly still blocks close after settlement.
    insert_ticket(&hub.store, "t-block-anom", "hub", &repo_str, 4, "active");
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let c1_db = c1_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-ba-1','W1','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                 VALUES('r-ba-1','t-block-anom','hub','w-ba-1','req-ba-1',?1,'agy','work','mirror','main',?2,?3,'done','agent','now','now')",
                params![repo_db, base_db, c1_db],
            )?;
            Ok(())
        })
        .unwrap();

    let gate = hub
        .store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id: "r-ba-1".into(),
                repo_slug: "org/repo".into(),
                branch: "feature/ba".into(),
                base_sha: base_sha.clone(),
                head_sha: c1_sha.clone(),
                touched_paths: vec![],
            },
            None,
            Some(polyclave_proto::ScmPolicy::DesignatedMerger),
            Some("designated-bot".into()),
        )
        .unwrap();
    hub.store
        .record_pr_opened(&gate.id, 99, "https://github.com/org/repo/pull/99")
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate.id, &c1_sha).unwrap();
    let awaiting = hub.store.approve_pr_gate(&gate.id, &c1_sha).unwrap();
    hub.store.record_merger_comment(&gate.id, &c1_sha).unwrap();
    let (_, anomaly) = hub
        .store
        .record_remote_merge(&awaiting, &c1_sha, Some("impostor"))
        .unwrap();
    assert_eq!(anomaly, Some("designated merger does not match"));

    let settle_b = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-block-anom/settle-lead-merge",
            json!({ "merged_sha": c1_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(settle_b.status(), StatusCode::OK);

    let close_anom = app
        .oneshot(authed_post(
            "/api/tickets/t-block-anom/close",
            json!({ "status": "done" }),
        ))
        .await
        .unwrap();
    assert_eq!(close_anom.status(), StatusCode::CONFLICT);
    assert_eq!(
        hub.store
            .hub_ticket_mandate("t-block-anom")
            .unwrap()
            .0
            .status,
        "active"
    );

    hub.close().await;
}

#[test]
fn parse_git_cherry_output_rejects_empty_missing_and_garbled_lines() {
    let sha1 = "0123456789abcdef0123456789abcdef01234567";
    let sha2 = "fedcba9876543210fedcba9876543210fedcba98";
    let sha3 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    assert_eq!(parse_git_cherry_output(&format!("- {sha1}\n")), Ok(1));
    assert_eq!(
        parse_git_cherry_output(&format!("- {sha1}\r\n- {sha2}\r\n")),
        Ok(2)
    );
    assert_eq!(
        parse_git_cherry_output(""),
        Err(GitCherryParseError::EmptyRange)
    );
    assert_eq!(
        parse_git_cherry_output("\n"),
        Err(GitCherryParseError::UnexpectedLine(String::new()))
    );
    assert_eq!(
        parse_git_cherry_output(&format!("- {sha1}\n+ {sha2}\n+ {sha3}\n")),
        Err(GitCherryParseError::MissingCommit(sha2.to_owned()))
    );
    assert_eq!(
        parse_git_cherry_output("- deadbeef\n"),
        Err(GitCherryParseError::UnexpectedLine("- deadbeef".to_owned()))
    );
    assert_eq!(
        parse_git_cherry_output(&format!("-{sha1}\n")),
        Err(GitCherryParseError::UnexpectedLine(format!("-{sha1}")))
    );
    assert_eq!(
        parse_git_cherry_output(&format!("- {sha1} extra\n")),
        Err(GitCherryParseError::UnexpectedLine(format!(
            "- {sha1} extra"
        )))
    );
    assert_eq!(
        parse_git_cherry_output("warning: unexpected\n"),
        Err(GitCherryParseError::UnexpectedLine(
            "warning: unexpected".to_owned()
        ))
    );
}

#[tokio::test]
async fn lead_merge_settlement_accepts_rebased_chained_runs_and_closes_ticket_done() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Two chained Worker Runs on a lead branch, second based on first's result.
    git_cmd(&repo, &["checkout", "-b", "lead/rebased-chain"]);
    std::fs::write(repo.join("one.txt"), "one\n").unwrap();
    git_cmd(&repo, &["add", "one.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit 1"]);
    let c1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    std::fs::write(repo.join("two.txt"), "two\n").unwrap();
    git_cmd(&repo, &["add", "two.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit 2"]);
    let c2_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    // Main gains an unrelated commit, then both Run commits are cherry-picked onto main,
    // plus a later commit on top.
    git_cmd(&repo, &["checkout", "main"]);
    std::fs::write(repo.join("docs.txt"), "unrelated docs\n").unwrap();
    git_cmd(&repo, &["add", "docs.txt"]);
    git_cmd(&repo, &["commit", "-m", "unrelated main commit"]);
    git_cmd(&repo, &["cherry-pick", &c1_sha]);
    git_cmd(&repo, &["cherry-pick", &c2_sha]);
    std::fs::write(repo.join("after.txt"), "later commit\n").unwrap();
    git_cmd(&repo, &["add", "after.txt"]);
    git_cmd(&repo, &["commit", "-m", "later commit on main"]);
    let merged_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    let ticket_id = "t-rebased-chain";
    insert_ticket(&hub.store, ticket_id, "hub", &repo_str, 4, "active");
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let c1_db = c1_sha.clone();
    let c2_db = c2_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-rb-1','W1','worker',?1,'api','m1','now'),
                       ('w-rb-2','W2','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                 VALUES('r-rb-1',?1,'hub','w-rb-1','req-rb-1',?2,'agy','task1','mirror','main',?3,?4,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z'),
                       ('r-rb-2',?1,'hub','w-rb-2','req-rb-2',?2,'agy','task2','mirror','lead/rebased-chain',?4,?5,'done','agent',NULL,0,'2026-12-18T00:00:02Z','2026-12-18T00:00:02Z')",
                params![ticket_id, repo_db, base_db, c1_db, c2_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);
    let settle_uri = format!("/api/tickets/{ticket_id}/settle-lead-merge");
    let close_uri = format!("/api/tickets/{ticket_id}/close");

    let settled = app
        .clone()
        .oneshot(authed_post(
            &settle_uri,
            json!({ "merged_sha": merged_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(settled.status(), StatusCode::OK);
    let body = axum::body::to_bytes(settled.into_body(), usize::MAX)
        .await
        .unwrap();
    let settled_json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(settled_json["ticket_id"], ticket_id);
    assert_eq!(settled_json["merged_sha"], merged_sha);
    assert_eq!(settled_json["merger"], "merge-reviewer");
    let runs = settled_json["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0]["run_id"], "r-rb-1");
    assert_eq!(runs[0]["result_sha"], c1_sha);
    assert_eq!(runs[0]["verified_by"], "patch_equivalent");
    assert_eq!(runs[1]["run_id"], "r-rb-2");
    assert_eq!(runs[1]["result_sha"], c2_sha);
    assert_eq!(runs[1]["verified_by"], "patch_equivalent");

    let stored = hub
        .store
        .lead_merge_settlement(ticket_id)
        .unwrap()
        .expect("settlement stored");
    assert_eq!(stored.runs.len(), 2);
    assert!(stored
        .runs
        .iter()
        .all(|r| r.verified_by == "patch_equivalent"));

    let repeat = app
        .clone()
        .oneshot(authed_post(
            &settle_uri,
            json!({ "merged_sha": merged_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(repeat.status(), StatusCode::OK);

    let closed = app
        .oneshot(authed_post(&close_uri, json!({ "status": "done" })))
        .await
        .unwrap();
    assert_eq!(closed.status(), StatusCode::OK);
    assert_eq!(
        hub.store.hub_ticket_mandate(ticket_id).unwrap().0.status,
        "done"
    );

    hub.close().await;
}

#[tokio::test]
async fn lead_merge_settlement_refuses_changed_missing_invalid_base_and_empty_range() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    git_cmd(&repo, &["checkout", "-b", "lead/rebased-bad"]);
    std::fs::write(repo.join("one.txt"), "one\n").unwrap();
    git_cmd(&repo, &["add", "one.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit 1"]);
    let c1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    std::fs::write(repo.join("two.txt"), "two\n").unwrap();
    git_cmd(&repo, &["add", "two.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit 2"]);
    let c2_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    // Main gains an unrelated commit, then faithfully cherry-picks c1_sha only.
    git_cmd(&repo, &["checkout", "main"]);
    std::fs::write(repo.join("docs.txt"), "unrelated docs\n").unwrap();
    git_cmd(&repo, &["add", "docs.txt"]);
    git_cmd(&repo, &["commit", "-m", "unrelated main commit"]);
    git_cmd(&repo, &["cherry-pick", &c1_sha]);
    let only_c1_main_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    // Then main adds a commit for two.txt whose content differs from c2_sha.
    std::fs::write(repo.join("two.txt"), "two-resolved-differently\n").unwrap();
    git_cmd(&repo, &["add", "two.txt"]);
    git_cmd(&repo, &["commit", "-m", "worker commit 2 changed"]);
    let changed_main_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    for tid in [
        "t-rebased-changed",
        "t-rebased-missing",
        "t-bad-base",
        "t-empty-range",
    ] {
        insert_ticket(&hub.store, tid, "hub", &repo_str, 4, "active");
    }
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let c1_db = c1_sha.clone();
    let c2_db = c2_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-chg-1','W1','worker',?1,'api','m1','now'),
                       ('w-chg-2','W2','worker',?1,'api','m1','now'),
                       ('w-miss-1','W3','worker',?1,'api','m1','now'),
                       ('w-miss-2','W4','worker',?1,'api','m1','now'),
                       ('w-bad-base','W5','worker',?1,'api','m1','now'),
                       ('w-empty-range','W6','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                 VALUES('r-chg-1','t-rebased-changed','hub','w-chg-1','req-chg-1',?1,'agy','task1','mirror','main',?2,?3,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z'),
                       ('r-chg-2','t-rebased-changed','hub','w-chg-2','req-chg-2',?1,'agy','task2','mirror','lead/rebased-bad',?3,?4,'done','agent',NULL,0,'2026-12-18T00:00:02Z','2026-12-18T00:00:02Z'),
                       ('r-miss-1','t-rebased-missing','hub','w-miss-1','req-miss-1',?1,'agy','task1','mirror','main',?2,?3,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z'),
                       ('r-miss-2','t-rebased-missing','hub','w-miss-2','req-miss-2',?1,'agy','task2','mirror','lead/rebased-bad',?3,?4,'done','agent',NULL,0,'2026-12-18T00:00:02Z','2026-12-18T00:00:02Z'),
                       ('r-bad-base','t-bad-base','hub','w-bad-base','req-bad-base',?1,'agy','task1','mirror','main','not-a-sha',?3,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z'),
                       ('r-empty-range','t-empty-range','hub','w-empty-range','req-empty-range',?1,'agy','task1','mirror','main',?3,?3,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z')",
                params![repo_db, base_db, c1_db, c2_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);

    // 1. Changed content in rebased commit is refused and names the changed Run and commit.
    let changed_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-rebased-changed/settle-lead-merge",
            json!({ "merged_sha": changed_main_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(changed_res.status(), StatusCode::CONFLICT);
    let changed_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(changed_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let changed_msg = changed_body["message"].as_str().unwrap_or("");
    assert!(
        changed_msg.contains("r-chg-2") && changed_msg.contains(&c2_sha),
        "expected r-chg-2 and {c2_sha} in {changed_body:?}"
    );
    assert!(
        !changed_msg.contains("r-chg-1"),
        "faithful r-chg-1 must not be blamed: {changed_body:?}"
    );
    assert!(hub
        .store
        .lead_merge_settlement("t-rebased-changed")
        .unwrap()
        .is_none());

    // 2. Missing Run commit is refused and names the missing Run and commit.
    let missing_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-rebased-missing/settle-lead-merge",
            json!({ "merged_sha": only_c1_main_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(missing_res.status(), StatusCode::CONFLICT);
    let missing_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(missing_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let missing_msg = missing_body["message"].as_str().unwrap_or("");
    assert!(
        missing_msg.contains("r-miss-2") && missing_msg.contains(&c2_sha),
        "expected r-miss-2 and {c2_sha} in {missing_body:?}"
    );
    assert!(
        !missing_msg.contains("r-miss-1"),
        "faithful r-miss-1 must not be blamed: {missing_body:?}"
    );
    assert!(hub
        .store
        .lead_merge_settlement("t-rebased-missing")
        .unwrap()
        .is_none());

    // 3. Invalid base_sha is refused and names the Run.
    let bad_base_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-bad-base/settle-lead-merge",
            json!({ "merged_sha": only_c1_main_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(bad_base_res.status(), StatusCode::CONFLICT);
    let bad_base_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(bad_base_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let bad_base_msg = bad_base_body["message"].as_str().unwrap_or("");
    assert!(
        bad_base_msg.contains("r-bad-base") && bad_base_msg.contains("base_sha"),
        "expected r-bad-base and base_sha in {bad_base_body:?}"
    );
    assert!(hub
        .store
        .lead_merge_settlement("t-bad-base")
        .unwrap()
        .is_none());

    // 4. Empty range while result_sha is not an ancestor is refused and names the Run.
    let empty_range_res = app
        .oneshot(authed_post(
            "/api/tickets/t-empty-range/settle-lead-merge",
            json!({ "merged_sha": only_c1_main_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(empty_range_res.status(), StatusCode::CONFLICT);
    let empty_range_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(empty_range_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let empty_range_msg = empty_range_body["message"].as_str().unwrap_or("");
    assert!(
        empty_range_msg.contains("r-empty-range") && empty_range_msg.contains("empty"),
        "expected r-empty-range and empty in {empty_range_body:?}"
    );
    assert!(hub
        .store
        .lead_merge_settlement("t-empty-range")
        .unwrap()
        .is_none());

    hub.close().await;
}

#[tokio::test]
async fn lead_merge_settlement_ancestor_run_reports_ancestor_verified_by() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    git_cmd(&repo, &["checkout", "-b", "lead/ancestor-vb"]);
    std::fs::write(repo.join("anc.txt"), "anc\n").unwrap();
    git_cmd(&repo, &["add", "anc.txt"]);
    git_cmd(&repo, &["commit", "-m", "ancestor worker commit"]);
    let c1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    git_cmd(&repo, &["checkout", "main"]);
    git_cmd(&repo, &["merge", "--ff-only", "lead/ancestor-vb"]);

    let ticket_id = "t-ancestor-vb";
    insert_ticket(&hub.store, ticket_id, "hub", &repo_str, 2, "active");
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let c1_db = c1_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-anc-1','W1','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                 VALUES('r-anc-1',?1,'hub','w-anc-1','req-anc-1',?2,'agy','task1','mirror','main',?3,?4,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z')",
                params![ticket_id, repo_db, base_db, c1_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);
    let settled = app
        .oneshot(authed_post(
            &format!("/api/tickets/{ticket_id}/settle-lead-merge"),
            json!({ "merged_sha": c1_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(settled.status(), StatusCode::OK);
    let body = axum::body::to_bytes(settled.into_body(), usize::MAX)
        .await
        .unwrap();
    let settled_json: Value = serde_json::from_slice(&body).unwrap();
    let runs = settled_json["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["run_id"], "r-anc-1");
    assert_eq!(runs[0]["verified_by"], "ancestor");

    let stored = hub
        .store
        .lead_merge_settlement(ticket_id)
        .unwrap()
        .expect("settlement stored");
    assert_eq!(stored.runs[0].verified_by, "ancestor");

    hub.close().await;
}

#[tokio::test]
async fn lead_merge_settlement_refuses_merge_commit_and_non_ancestor_base_in_run_range() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Side branch with a regular commit whose patch will be cherry-picked onto main.
    git_cmd(&repo, &["checkout", "-b", "lead/side-commit"]);
    std::fs::write(repo.join("good.txt"), "good\n").unwrap();
    git_cmd(&repo, &["add", "good.txt"]);
    git_cmd(&repo, &["commit", "-m", "good change"]);
    let good_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    // Run branch merges the side branch with --no-ff and introduces an extra unverified file
    // in the merge commit itself (git cherry omits merge commits).
    git_cmd(&repo, &["checkout", "-b", "lead/with-merge", &base_sha]);
    git_cmd(
        &repo,
        &["merge", "--no-ff", "--no-commit", "lead/side-commit"],
    );
    std::fs::write(repo.join("evil.txt"), "evil\n").unwrap();
    git_cmd(&repo, &["add", "evil.txt"]);
    git_cmd(&repo, &["commit", "-m", "merge with extra file"]);
    let merge_result_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    // Main advances with an unrelated commit and cherry-picks only good_sha.
    git_cmd(&repo, &["checkout", "main"]);
    std::fs::write(repo.join("docs.txt"), "unrelated docs\n").unwrap();
    git_cmd(&repo, &["add", "docs.txt"]);
    git_cmd(&repo, &["commit", "-m", "unrelated main commit"]);
    let unrelated_main_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    git_cmd(&repo, &["cherry-pick", &good_sha]);
    let merged_sha = git_cmd(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    for tid in ["t-merge-in-range", "t-non-ancestor-base"] {
        insert_ticket(&hub.store, tid, "hub", &repo_str, 2, "active");
    }
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let merge_res_db = merge_result_sha.clone();
    let good_db = good_sha.clone();
    let unrelated_db = unrelated_main_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-merge-1','WM','worker',?1,'api','m1','now'),
                       ('w-nonanc-1','WN','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                 VALUES('r-merge-1','t-merge-in-range','hub','w-merge-1','req-merge-1',?1,'agy','task1','mirror','main',?2,?3,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z'),
                       ('r-nonanc-1','t-non-ancestor-base','hub','w-nonanc-1','req-nonanc-1',?1,'agy','task1','mirror','main',?4,?5,'done','agent',NULL,0,'2026-12-18T00:00:01Z','2026-12-18T00:00:01Z')",
                params![repo_db, base_db, merge_res_db, unrelated_db, good_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);

    // 1. Merge commit inside <base_sha>..<result_sha> is refused and names the Run.
    let merge_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-merge-in-range/settle-lead-merge",
            json!({ "merged_sha": merged_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(merge_res.status(), StatusCode::CONFLICT);
    let merge_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(merge_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let merge_msg = merge_body["message"].as_str().unwrap_or("");
    assert!(
        merge_msg.contains("r-merge-1")
            && merge_msg.contains("merge commit")
            && merge_msg.contains(&merge_result_sha),
        "expected r-merge-1, merge commit, and {merge_result_sha} in {merge_body:?}"
    );
    assert!(hub
        .store
        .lead_merge_settlement("t-merge-in-range")
        .unwrap()
        .is_none());

    // 2. base_sha that is not an ancestor of result_sha is refused and names the Run.
    let nonanc_res = app
        .oneshot(authed_post(
            "/api/tickets/t-non-ancestor-base/settle-lead-merge",
            json!({ "merged_sha": merged_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(nonanc_res.status(), StatusCode::CONFLICT);
    let nonanc_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(nonanc_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let nonanc_msg = nonanc_body["message"].as_str().unwrap_or("");
    assert!(
        nonanc_msg.contains("r-nonanc-1")
            && nonanc_msg.contains(&unrelated_main_sha)
            && nonanc_msg.contains("not an ancestor"),
        "expected r-nonanc-1, {unrelated_main_sha}, and not an ancestor in {nonanc_body:?}"
    );
    assert!(hub
        .store
        .lead_merge_settlement("t-non-ancestor-base")
        .unwrap()
        .is_none());

    hub.close().await;
}

#[test]
fn validate_git_cherry_lines_rejects_malformed_trailing_lines() {
    let sha1 = "0123456789abcdef0123456789abcdef01234567";
    let sha2 = "fedcba9876543210fedcba9876543210fedcba98";
    assert_eq!(
        validate_git_cherry_lines(&format!("- {sha1}\n+ {sha2}\n")),
        Ok(())
    );
    assert_eq!(
        validate_git_cherry_lines(&format!("+ {sha1}\ngarbage\n")),
        Err(GitCherryParseError::UnexpectedLine("garbage".to_owned()))
    );
    assert_eq!(
        validate_git_cherry_lines(&format!("+ {sha1}\n\n")),
        Err(GitCherryParseError::UnexpectedLine(String::new()))
    );
    assert_eq!(
        validate_git_cherry_lines(&format!("+ {sha1}\n+ deadbeef\n")),
        Err(GitCherryParseError::UnexpectedLine("+ deadbeef".to_owned()))
    );
}

fn create_squash_commit(repo: &FsPath, parent: &str, tree_from: &str, msg: &str) -> String {
    let tree = git_cmd(repo, &["rev-parse", &format!("{tree_from}^{{tree}}")]);
    git_cmd(repo, &["commit-tree", &tree, "-p", parent, "-m", msg])
}

#[tokio::test]
async fn lead_merge_settlement_accepts_exact_squash_chain_reopens_replays_and_closes_done() {
    let (dir, hub, _rx) = test_hub().await;
    let db_path = dir.path().join("hub.db");
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Two chained Runs spanning 3 commits on a lead branch (Run 1: 1 commit, Run 2: 2 commits).
    git_cmd(&repo, &["checkout", "-b", "lead/squash-chain"]);
    std::fs::write(repo.join("part1.txt"), "part 1\n").unwrap();
    git_cmd(&repo, &["add", "part1.txt"]);
    git_cmd(&repo, &["commit", "-m", "run1 commit1"]);
    let r1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    std::fs::write(repo.join("part2.txt"), "part 2\n").unwrap();
    git_cmd(&repo, &["add", "part2.txt"]);
    git_cmd(&repo, &["commit", "-m", "run2 commit1"]);
    std::fs::write(repo.join("part3.txt"), "part 3\n").unwrap();
    git_cmd(&repo, &["add", "part3.txt"]);
    git_cmd(&repo, &["commit", "-m", "run2 commit2"]);
    let r2_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    // Squash all 3 commits onto the exact same base, then add a later report commit on main.
    git_cmd(&repo, &["checkout", "main"]);
    git_cmd(&repo, &["merge", "--squash", "lead/squash-chain"]);
    git_cmd(&repo, &["commit", "-m", "squash of 3 chained commits"]);
    let squash_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("REPORT.md"), "handoff report\n").unwrap();
    git_cmd(&repo, &["add", "REPORT.md"]);
    git_cmd(&repo, &["commit", "-m", "later report on main"]);
    let report_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    // Confirm the previous per-commit patch-equivalence verifier genuinely saw missing patches.
    let cherry_r1 = run_clean_git(&repo, &["cherry", &squash_sha, &r1_sha, &base_sha]).unwrap();
    assert!(cherry_r1.status.success());
    assert!(matches!(
        parse_git_cherry_output(std::str::from_utf8(&cherry_r1.stdout).unwrap()),
        Err(GitCherryParseError::MissingCommit(_))
    ));
    let cherry_r2 = run_clean_git(&repo, &["cherry", &squash_sha, &r2_sha, &r1_sha]).unwrap();
    assert!(cherry_r2.status.success());
    assert!(matches!(
        parse_git_cherry_output(std::str::from_utf8(&cherry_r2.stdout).unwrap()),
        Err(GitCherryParseError::MissingCommit(_))
    ));

    // Seed two tickets: normal order and reversed timestamps (r2 created_at < r1 created_at).
    for tid in ["t-squash-ok", "t-squash-reversed-ts"] {
        insert_ticket(&hub.store, tid, "hub", &repo_str, 4, "active");
    }
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let r1_db = r1_sha.clone();
    let r2_db = r2_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-sq-1','W1','worker',?1,'api','m1','now'),
                       ('w-sq-2','W2','worker',?1,'api','m1','now'),
                       ('w-sq-3','W3','worker',?1,'api','m1','now'),
                       ('w-sq-4','W4','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                 VALUES('r-sq-1','t-squash-ok','hub','w-sq-1','req-sq-1',?1,'agy','task1','mirror','main',?2,?3,'done','agent',NULL,0,'2026-12-19T00:00:01Z','2026-12-19T00:00:01Z'),
                       ('r-sq-2','t-squash-ok','hub','w-sq-2','req-sq-2',?1,'agy','task2','mirror','lead/squash-chain',?3,?4,'done','agent',NULL,0,'2026-12-19T00:00:02Z','2026-12-19T00:00:02Z'),
                       ('r-sq-rev-1','t-squash-reversed-ts','hub','w-sq-3','req-sq-rev-1',?1,'agy','task1','mirror','main',?2,?3,'done','agent',NULL,0,'2026-12-19T00:00:10Z','2026-12-19T00:00:10Z'),
                       ('r-sq-rev-2','t-squash-reversed-ts','hub','w-sq-4','req-sq-rev-2',?1,'agy','task2','mirror','lead/squash-chain',?3,?4,'done','agent',NULL,0,'2026-12-19T00:00:01Z','2026-12-19T00:00:01Z')",
                params![repo_db, base_db, r1_db, r2_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);

    // Passing the later report SHA instead of the squash SHA is refused.
    let report_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-squash-ok/settle-lead-merge",
            json!({ "merged_sha": report_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(report_res.status(), StatusCode::CONFLICT);
    assert!(hub
        .store
        .lead_merge_settlement("t-squash-ok")
        .unwrap()
        .is_none());

    // Passing the exact squash SHA succeeds, does not auto-close, persists on reopen, replays idempotently, and closes done.
    let settle_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-squash-ok/settle-lead-merge",
            json!({ "merged_sha": squash_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(settle_res.status(), StatusCode::OK);
    let settled_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(settle_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(settled_json["ticket_id"], "t-squash-ok");
    assert_eq!(settled_json["merged_sha"], squash_sha);
    assert_eq!(settled_json["merger"], "merge-reviewer");
    let verified_at = settled_json["verified_at"].as_str().unwrap().to_owned();
    let runs = settled_json["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0]["run_id"], "r-sq-1");
    assert_eq!(runs[0]["result_sha"], r1_sha);
    assert_eq!(runs[0]["verified_by"], "squash_equivalent");
    assert_eq!(runs[1]["run_id"], "r-sq-2");
    assert_eq!(runs[1]["result_sha"], r2_sha);
    assert_eq!(runs[1]["verified_by"], "squash_equivalent");
    assert_eq!(
        hub.store
            .hub_ticket_mandate("t-squash-ok")
            .unwrap()
            .0
            .status,
        "active"
    );

    // Verify persisted evidence after reopening the SQLite store.
    let reopened = Store::open(&db_path).unwrap();
    let stored = reopened
        .lead_merge_settlement("t-squash-ok")
        .unwrap()
        .expect("settlement persisted");
    assert_eq!(stored.merged_sha, squash_sha);
    assert_eq!(stored.merger, "merge-reviewer");
    assert_eq!(stored.verified_at, verified_at);
    assert_eq!(stored.runs.len(), 2);
    assert!(stored.runs.iter().any(|r| r.run_id == "r-sq-1"
        && r.result_sha == r1_sha
        && r.verified_by == "squash_equivalent"));
    assert!(stored.runs.iter().any(|r| r.run_id == "r-sq-2"
        && r.result_sha == r2_sha
        && r.verified_by == "squash_equivalent"));

    // Idempotent repeat returns the same settlement.
    let repeat_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-squash-ok/settle-lead-merge",
            json!({ "merged_sha": squash_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(repeat_res.status(), StatusCode::OK);
    let repeat_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(repeat_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(repeat_json["verified_at"], verified_at);
    assert_eq!(repeat_json["merged_sha"], squash_sha);

    // Normal close done succeeds after settlement.
    let close_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-squash-ok/close",
            json!({ "status": "done" }),
        ))
        .await
        .unwrap();
    assert_eq!(close_res.status(), StatusCode::OK);
    assert_eq!(
        hub.store
            .hub_ticket_mandate("t-squash-ok")
            .unwrap()
            .0
            .status,
        "done"
    );

    // Reversed timestamps still order by base/result linkage and settle cleanly.
    let rev_res = app
        .oneshot(authed_post(
            "/api/tickets/t-squash-reversed-ts/settle-lead-merge",
            json!({ "merged_sha": squash_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(rev_res.status(), StatusCode::OK);
    let rev_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(rev_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let rev_runs = rev_json["runs"].as_array().unwrap();
    assert_eq!(rev_runs.len(), 2);
    assert!(rev_runs
        .iter()
        .all(|r| r["verified_by"] == "squash_equivalent"));

    hub.close().await;
}

#[tokio::test]
async fn lead_merge_settlement_squash_supports_multi_commit_single_run_and_manual_accept_rules() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Multi-commit single Run (2 commits).
    git_cmd(&repo, &["checkout", "-b", "lead/multi-single"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git_cmd(&repo, &["add", "a.txt"]);
    git_cmd(&repo, &["commit", "-m", "single run c1"]);
    let c1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("b.txt"), "b\n").unwrap();
    git_cmd(&repo, &["add", "b.txt"]);
    git_cmd(&repo, &["commit", "-m", "single run c2"]);
    let c2_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    git_cmd(&repo, &["checkout", "main"]);
    git_cmd(&repo, &["merge", "--squash", "lead/multi-single"]);
    git_cmd(&repo, &["commit", "-m", "squash multi-commit single run"]);
    let squash_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    // Single-commit Run squashed/amended on same base (must be refused: < 2 commits).
    git_cmd(&repo, &["checkout", "-b", "lead/one-commit", &base_sha]);
    std::fs::write(repo.join("only.txt"), "only\n").unwrap();
    git_cmd(&repo, &["add", "only.txt"]);
    git_cmd(&repo, &["commit", "-m", "only commit"]);
    let only_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let one_squash_sha = create_squash_commit(&repo, &base_sha, &only_sha, "amended single commit");
    git_cmd(&repo, &["branch", "one-squash-branch", &one_squash_sha]);
    // Make one_squash_sha reachable from main via a separate ref update? Use a merge on main so main keeps squash_sha too.
    git_cmd(&repo, &["checkout", "main"]);
    git_cmd(
        &repo,
        &[
            "merge",
            "--no-ff",
            "one-squash-branch",
            "-m",
            "include one-squash",
        ],
    );

    for tid in [
        "t-sq-single-multi",
        "t-sq-single-one",
        "t-sq-unresolved",
        "t-sq-manual",
    ] {
        insert_ticket(&hub.store, tid, "hub", &repo_str, 4, "active");
    }
    let repo_db = repo_str.clone();
    let base_db = base_sha.clone();
    let c1_db = c1_sha.clone();
    let c2_db = c2_sha.clone();
    let only_db = only_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-ms-1','W1','worker',?1,'api','m1','now'),
                       ('w-ms-2','W2','worker',?1,'api','m1','now'),
                       ('w-ms-3','W3','worker',?1,'api','m1','now'),
                       ('w-ms-4','W4','worker',?1,'api','m1','now'),
                       ('w-ms-5','W5','worker',?1,'api','m1','now'),
                       ('w-ms-6','W6','worker',?1,'api','m1','now')",
                [&repo_db],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                 VALUES('r-ms-1','t-sq-single-multi','hub','w-ms-1','req-ms-1',?1,'agy','task','mirror','main',?2,?4,'done','agent',NULL,0,'2026-12-19T00:00:01Z','2026-12-19T00:00:01Z'),
                       ('r-one-1','t-sq-single-one','hub','w-ms-2','req-one-1',?1,'agy','task','mirror','main',?2,?5,'done','agent',NULL,0,'2026-12-19T00:00:01Z','2026-12-19T00:00:01Z'),
                       ('r-unres-1','t-sq-unresolved','hub','w-ms-3','req-unres-1',?1,'agy','task','mirror','main',?2,?4,'done','agent',NULL,0,'2026-12-19T00:00:01Z','2026-12-19T00:00:01Z'),
                       ('r-unres-2','t-sq-unresolved','hub','w-ms-4','req-unres-2',?1,'agy','pending','mirror','main',?4,NULL,'running',NULL,NULL,0,'2026-12-19T00:00:02Z','2026-12-19T00:00:02Z'),
                       ('r-man-1','t-sq-manual','hub','w-ms-5','req-man-1',?1,'agy','task1','mirror','main',?2,?3,'done','agent',NULL,0,'2026-12-19T00:00:01Z','2026-12-19T00:00:01Z'),
                       ('r-man-2','t-sq-manual','hub','w-ms-6','req-man-2',?1,'agy','task2','mirror','lead/multi-single',?3,?4,'done','user','accept',0,'2026-12-19T00:00:02Z','2026-12-19T00:00:02Z')",
                params![repo_db, base_db, c1_db, c2_db, only_db],
            )?;
            Ok(())
        })
        .unwrap();

    let app = daemon_router(&hub);

    // 1. Multi-commit single Run succeeds.
    let multi_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-sq-single-multi/settle-lead-merge",
            json!({ "merged_sha": squash_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(multi_res.status(), StatusCode::OK);
    let multi_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(multi_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(multi_json["runs"][0]["verified_by"], "squash_equivalent");
    assert_eq!(multi_json["runs"][0]["result_sha"], c2_sha);

    // 2. Single-commit Run with identical diff keeps using patch_equivalent (not squash_equivalent).
    let one_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-sq-single-one/settle-lead-merge",
            json!({ "merged_sha": one_squash_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(one_res.status(), StatusCode::OK);
    let one_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(one_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(one_json["runs"][0]["verified_by"], "patch_equivalent");

    // 3. Unresolved Run rule preserved: closing done is still refused after settlement.
    let unres_settle = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-sq-unresolved/settle-lead-merge",
            json!({ "merged_sha": squash_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(unres_settle.status(), StatusCode::OK);
    let unres_close = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-sq-unresolved/close",
            json!({ "status": "done" }),
        ))
        .await
        .unwrap();
    assert_eq!(unres_close.status(), StatusCode::CONFLICT);
    assert_eq!(
        hub.store
            .hub_ticket_mandate("t-sq-unresolved")
            .unwrap()
            .0
            .status,
        "active"
    );

    // 4. Manually accepted user Run is included and settled with squash_equivalent.
    let man_res = app
        .oneshot(authed_post(
            "/api/tickets/t-sq-manual/settle-lead-merge",
            json!({ "merged_sha": squash_sha, "merger": "merge-reviewer" }),
        ))
        .await
        .unwrap();
    assert_eq!(man_res.status(), StatusCode::OK);
    let man_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(man_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let man_runs = man_json["runs"].as_array().unwrap();
    assert_eq!(man_runs.len(), 2);
    assert!(man_runs
        .iter()
        .all(|r| r["verified_by"] == "squash_equivalent"));

    hub.close().await;
}

#[tokio::test]
async fn lead_merge_settlement_squash_refuses_partial_extra_wrong_parent_merge_and_side_branch() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Two chained Runs spanning 3 commits.
    git_cmd(&repo, &["checkout", "-b", "lead/sq-neg"]);
    std::fs::write(repo.join("f1.txt"), "one\n").unwrap();
    git_cmd(&repo, &["add", "f1.txt"]);
    git_cmd(&repo, &["commit", "-m", "r1 c1"]);
    let r1_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("f2.txt"), "two\n").unwrap();
    git_cmd(&repo, &["add", "f2.txt"]);
    git_cmd(&repo, &["commit", "-m", "r2 c1"]);
    std::fs::write(repo.join("f3.txt"), "three\n").unwrap();
    git_cmd(&repo, &["add", "f3.txt"]);
    git_cmd(&repo, &["commit", "-m", "r2 c2"]);
    let r2_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    // 1. Partial squash (only r1 content, missing r2).
    let partial_squash = create_squash_commit(&repo, &base_sha, &r1_sha, "partial squash");

    // 2. Extra content squash (r1 + r2 + extra.txt).
    git_cmd(&repo, &["checkout", "-b", "lead/sq-extra", &r2_sha]);
    std::fs::write(repo.join("extra.txt"), "extra\n").unwrap();
    git_cmd(&repo, &["add", "extra.txt"]);
    git_cmd(&repo, &["commit", "-m", "extra commit"]);
    let extra_tree_src = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let extra_squash = create_squash_commit(&repo, &base_sha, &extra_tree_src, "extra squash");

    // 3. Different parent with identical final tree.
    git_cmd(&repo, &["checkout", "-b", "lead/other-parent", &base_sha]);
    std::fs::write(repo.join("f1.txt"), "temp\n").unwrap();
    git_cmd(&repo, &["add", "f1.txt"]);
    git_cmd(&repo, &["commit", "-m", "different parent"]);
    let other_parent = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let wrong_parent_squash =
        create_squash_commit(&repo, &other_parent, &r2_sha, "wrong parent same tree");

    // 4. Merge commit with first parent = base_sha and identical final tree.
    let merge_same_tree = git_cmd(
        &repo,
        &[
            "commit-tree",
            &git_cmd(&repo, &["rev-parse", &format!("{r2_sha}^{{tree}}")]),
            "-p",
            &base_sha,
            "-p",
            &other_parent,
            "-m",
            "merge commit same tree",
        ],
    );

    // 5. Exact valid squash kept on a side branch outside main.
    let side_squash = create_squash_commit(&repo, &base_sha, &r2_sha, "exact squash on side");
    git_cmd(&repo, &["branch", "side/squash", &side_squash]);

    // Publish candidates 1..4 onto main (never side_squash).
    git_cmd(&repo, &["checkout", "main"]);
    for (branch, sha) in [
        ("tmp-partial", &partial_squash),
        ("tmp-extra", &extra_squash),
        ("tmp-wrong-parent", &wrong_parent_squash),
        ("tmp-merge-tree", &merge_same_tree),
    ] {
        git_cmd(&repo, &["branch", branch, sha]);
        git_cmd(&repo, &["merge", "--no-ff", branch, "-m", branch]);
    }

    for tid in [
        "t-sq-partial",
        "t-sq-extra",
        "t-sq-wrong-parent",
        "t-sq-merge-tree",
        "t-sq-side",
    ] {
        insert_ticket(&hub.store, tid, "hub", &repo_str, 4, "active");
        let repo_db = repo_str.clone();
        let base_db = base_sha.clone();
        let r1_db = r1_sha.clone();
        let r2_db = r2_sha.clone();
        let w1 = format!("w-{tid}-1");
        let w2 = format!("w-{tid}-2");
        let r1_id = format!("r-{tid}-1");
        let r2_id = format!("r-{tid}-2");
        hub.store
            .write(move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,'W1','worker',?3,'api','m1','now'),
                           (?2,'W2','worker',?3,'api','m1','now')",
                    params![w1, w2, repo_db],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                     VALUES(?1,?3,'hub',?4,?1,?6,'agy','task1','mirror','main',?7,?8,'done','agent',NULL,0,'2026-12-19T00:00:01Z','2026-12-19T00:00:01Z'),
                           (?2,?3,'hub',?5,?2,?6,'agy','task2','mirror','lead/sq-neg',?8,?9,'done','agent',NULL,0,'2026-12-19T00:00:02Z','2026-12-19T00:00:02Z')",
                    params![r1_id, r2_id, tid, w1, w2, repo_db, base_db, r1_db, r2_db],
                )?;
                Ok(())
            })
            .unwrap();
    }

    let app = daemon_router(&hub);
    for (tid, sha, expected_reason) in [
        (
            "t-sq-partial",
            &partial_squash,
            "does not match final result tree",
        ),
        (
            "t-sq-extra",
            &extra_squash,
            "does not match final result tree",
        ),
        (
            "t-sq-wrong-parent",
            &wrong_parent_squash,
            "does not match first base",
        ),
        (
            "t-sq-merge-tree",
            &merge_same_tree,
            "must have exactly 1 parent",
        ),
        ("t-sq-side", &side_squash, "is not in main"),
    ] {
        let res = app
            .clone()
            .oneshot(authed_post(
                &format!("/api/tickets/{tid}/settle-lead-merge"),
                json!({ "merged_sha": sha, "merger": "merge-reviewer" }),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CONFLICT, "{tid} must be refused");
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        let msg = body["message"].as_str().unwrap_or("");
        assert!(
            msg.contains(expected_reason),
            "{tid}: expected `{expected_reason}` in `{msg}`"
        );
        assert!(
            hub.store.lead_merge_settlement(tid).unwrap().is_none(),
            "{tid} must not write partial settlement"
        );
    }

    hub.close().await;
}

#[tokio::test]
async fn lead_merge_settlement_squash_refuses_broken_chains_empty_delta_and_zero_net_change() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = dir.path().join("repo");
    let base_sha = init_real_git_repo(&repo);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Linear chain A -> B -> C -> D (3 commits).
    git_cmd(&repo, &["checkout", "-b", "lead/sq-broken"]);
    std::fs::write(repo.join("b.txt"), "b\n").unwrap();
    git_cmd(&repo, &["add", "b.txt"]);
    git_cmd(&repo, &["commit", "-m", "commit B"]);
    let b_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("c.txt"), "c\n").unwrap();
    git_cmd(&repo, &["add", "c.txt"]);
    git_cmd(&repo, &["commit", "-m", "commit C"]);
    let c_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("d.txt"), "d\n").unwrap();
    git_cmd(&repo, &["add", "d.txt"]);
    git_cmd(&repo, &["commit", "-m", "commit D"]);
    let d_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let squash_d = create_squash_commit(&repo, &base_sha, &d_sha, "squash A..D");

    // Fork from A: A -> E.
    git_cmd(&repo, &["checkout", "-b", "lead/sq-fork", &base_sha]);
    std::fs::write(repo.join("e.txt"), "e\n").unwrap();
    git_cmd(&repo, &["add", "e.txt"]);
    git_cmd(&repo, &["commit", "-m", "commit E"]);
    let e_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    // Empty Run delta: A -> temp_add -> temp_rm (tree == tree(A), 2 commits), then -> after_empty.
    git_cmd(&repo, &["checkout", "-b", "lead/sq-empty-delta", &base_sha]);
    std::fs::write(repo.join("tmp.txt"), "tmp\n").unwrap();
    git_cmd(&repo, &["add", "tmp.txt"]);
    git_cmd(&repo, &["commit", "-m", "add tmp"]);
    git_cmd(&repo, &["rm", "tmp.txt"]);
    git_cmd(&repo, &["commit", "-m", "remove tmp"]);
    let empty_delta_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("real.txt"), "real\n").unwrap();
    git_cmd(&repo, &["add", "real.txt"]);
    git_cmd(&repo, &["commit", "-m", "real after empty delta"]);
    let after_empty_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let squash_after_empty = create_squash_commit(
        &repo,
        &base_sha,
        &after_empty_sha,
        "squash after empty delta",
    );

    // Zero net change across two non-empty Runs: r1 adds z.txt, r2 deletes z.txt.
    git_cmd(&repo, &["checkout", "-b", "lead/sq-zero-net", &base_sha]);
    std::fs::write(repo.join("z.txt"), "z\n").unwrap();
    git_cmd(&repo, &["add", "z.txt"]);
    git_cmd(&repo, &["commit", "-m", "add z"]);
    let zero_mid_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    git_cmd(&repo, &["rm", "z.txt"]);
    git_cmd(&repo, &["commit", "-m", "remove z"]);
    let zero_end_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let squash_zero = create_squash_commit(&repo, &base_sha, &zero_end_sha, "zero net squash");

    // Put squash commits on main.
    git_cmd(&repo, &["checkout", "main"]);
    for (branch, sha) in [
        ("tmp-sq-d", &squash_d),
        ("tmp-sq-after-empty", &squash_after_empty),
        ("tmp-sq-zero", &squash_zero),
    ] {
        git_cmd(&repo, &["branch", branch, sha]);
        git_cmd(&repo, &["merge", "--no-ff", branch, "-m", branch]);
    }

    struct ChainCase<'a> {
        tid: &'static str,
        links: [(&'a str, &'a str); 2],
        merged_sha: &'a str,
        expected_reason: &'a str,
    }
    let cases = [
        ChainCase {
            tid: "t-sq-missing-link",
            links: [(&base_sha, &b_sha), (&c_sha, &d_sha)],
            merged_sha: &squash_d,
            expected_reason: "broken or disconnected",
        },
        ChainCase {
            tid: "t-sq-fork",
            links: [(&base_sha, &b_sha), (&base_sha, &e_sha)],
            merged_sha: &squash_d,
            expected_reason: "fork or duplicate base_sha",
        },
        ChainCase {
            tid: "t-sq-duplicate",
            links: [(&base_sha, &b_sha), (&base_sha, &b_sha)],
            merged_sha: &squash_d,
            expected_reason: "fork or duplicate base_sha",
        },
        ChainCase {
            tid: "t-sq-cycle",
            links: [(&b_sha, &c_sha), (&c_sha, &b_sha)],
            merged_sha: &squash_d,
            expected_reason: "not an ancestor",
        },
        ChainCase {
            tid: "t-sq-empty-delta",
            links: [
                (&base_sha, &empty_delta_sha),
                (&empty_delta_sha, &after_empty_sha),
            ],
            merged_sha: &squash_after_empty,
            expected_reason: "empty net delta",
        },
        ChainCase {
            tid: "t-sq-zero-net",
            links: [(&base_sha, &zero_mid_sha), (&zero_mid_sha, &zero_end_sha)],
            merged_sha: &squash_zero,
            expected_reason: "zero net change",
        },
    ];

    let app = daemon_router(&hub);
    for ChainCase {
        tid,
        links,
        merged_sha,
        expected_reason,
    } in cases
    {
        insert_ticket(&hub.store, tid, "hub", &repo_str, 4, "active");
        let repo_db = repo_str.clone();
        let owned_links: Vec<(String, String)> = links
            .into_iter()
            .map(|(b, r)| (b.to_owned(), r.to_owned()))
            .collect();
        hub.store
            .write(move |db| {
                for (i, (b, r)) in owned_links.into_iter().enumerate() {
                    let wid = format!("w-{tid}-{i}");
                    let rid = format!("r-{tid}-{i}");
                    let ts = format!("2026-12-19T00:00:0{}Z", i + 1);
                    db.execute(
                        "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES(?1,'W','worker',?2,'api','m1','now')",
                        params![wid, repo_db],
                    )?;
                    db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,review_only,created_at,updated_at)
                         VALUES(?1,?2,'hub',?3,?1,?4,'agy','task','mirror','main',?5,?6,'done','agent',NULL,0,?7,?7)",
                        params![rid, tid, wid, repo_db, b, r, ts],
                    )?;
                }
                Ok(())
            })
            .unwrap();

        let res = app
            .clone()
            .oneshot(authed_post(
                &format!("/api/tickets/{tid}/settle-lead-merge"),
                json!({ "merged_sha": merged_sha, "merger": "merge-reviewer" }),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CONFLICT, "{tid} must be refused");
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        let msg = body["message"].as_str().unwrap_or("");
        assert!(
            msg.contains(expected_reason),
            "{tid}: expected `{expected_reason}` in `{msg}`"
        );
        assert!(
            hub.store.lead_merge_settlement(tid).unwrap().is_none(),
            "{tid} must not write partial settlement"
        );
    }

    hub.close().await;
}

#[tokio::test]
async fn delivery_preview_returns_read_only_ticket_owned_plan_without_ref_mutations() {
    let (dir, hub, _rx) = test_hub().await;
    let lead_branch = "lead/preview-ok";
    let (repo, _run1_id, _run2_id, base_sha, c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, lead_branch);
    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror = hub.runs.git.mirror_path(&repo);
    assert!(mirror.is_dir(), "fixture mirror must exist");

    // Configure a synthetic credential-bearing origin URL; preview must never read or leak it.
    let synthetic_secret = "fixture-only-preview-secret-value";
    git_cmd(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://user:{synthetic_secret}@example.invalid/org/repo.git"),
        ],
    );

    hub.store
        .set_project_control_state(
            &repo_str,
            polyclave_store::ControlMode::ExternalHub,
            Some(1),
            Some("external-lead"),
        )
        .unwrap();

    let repo_refs_before = git_cmd(&repo, &["for-each-ref"]);
    let mirror_refs_before = git_cmd(&mirror, &["for-each-ref"]);
    let gates_before = hub.store.list_pr_gates().unwrap();

    let app = daemon_router(&hub);
    let res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-b2/delivery-preview",
            json!({ "lead_branch": lead_branch, "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let raw = res.into_body().collect().await.unwrap().to_bytes();
    let raw_text = String::from_utf8_lossy(&raw);
    assert!(!raw_text.contains(synthetic_secret));
    assert!(!raw_text.contains(&repo_str));

    let body: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(body["ticket_id"], "t-b2");
    assert_eq!(body["ticket_status"], "active");
    assert_eq!(body["source_branch"], lead_branch);
    assert_eq!(body["source_ref"], format!("refs/heads/{lead_branch}"));
    assert_eq!(body["source_sha"], c2_sha);
    assert_eq!(body["target_branch"], "main");
    assert_eq!(body["target_ref"], "refs/heads/main");
    assert_eq!(body["target_sha"], base_sha);
    assert_eq!(body["control_mode"], "external_hub");
    assert_eq!(body["control_epoch"], 2);
    assert_eq!(body["range"], format!("{base_sha}..{c2_sha}"));
    assert_eq!(body["commit_shas"], json!([c1_sha, c2_sha]));
    assert_eq!(body["commit_count"], 2);
    assert_eq!(body["remote_state"], "unknown");
    assert_eq!(body["publish_authorized"], false);
    assert_eq!(
        body["missing_gates"],
        json!([
            "independent_review",
            "host_checks",
            "privacy_scan",
            "remote_verification",
            "ci_status",
            "approval"
        ])
    );

    // Paused host is surfaced in missing_gates while keeping preview read-only.
    hub.store
        .set_pause(true, Some("maintenance".to_owned()))
        .unwrap();
    let paused_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-b2/delivery-preview",
            json!({ "lead_branch": lead_branch, "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(paused_res.status(), StatusCode::OK);
    let paused_body: Value =
        serde_json::from_slice(&paused_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(paused_body["publish_authorized"], false);
    assert_eq!(paused_body["remote_state"], "unknown");
    assert!(paused_body["missing_gates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g == "daemon_paused"));
    hub.store.set_pause(false, None).unwrap();

    // Matching approved + host-checked gate clears only those local gates; remote/privacy/CI remain missing.
    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: "rb0000002".into(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: lead_branch.into(),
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
    // A skipped check must NOT clear `host_checks`.
    hub.store
        .record_pr_gate_check(
            &gate.id,
            polyclave_store::NewPrGateCheck {
                checked_sha: c2_sha.clone(),
                command: "cargo test --locked".into(),
                exit_status: 0,
                output: "skipped".into(),
                passed: true,
                skipped: true,
            },
        )
        .unwrap();
    let skipped_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-b2/delivery-preview",
            json!({ "lead_branch": lead_branch, "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(skipped_res.status(), StatusCode::OK);
    let skipped_body: Value =
        serde_json::from_slice(&skipped_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert!(skipped_body["missing_gates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g == "host_checks"));

    hub.store
        .record_pr_gate_check(
            &gate.id,
            polyclave_store::NewPrGateCheck {
                checked_sha: c2_sha.clone(),
                command: "cargo test --locked".into(),
                exit_status: 0,
                output: "ok".into(),
                passed: true,
                skipped: false,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Approved)
        .unwrap();
    hub.store.await_human_approval(&gate.id, &c2_sha).unwrap();
    // Simulate a recorded approval without mutating refs/heads/main.
    let gate_id_for_approve = gate.id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE pr_gates SET status='approved', approved_at='2026-12-20T00:00:00Z' WHERE id=?1",
                [&gate_id_for_approve],
            )?;
            Ok(())
        })
        .unwrap();

    let checked_res = app
        .oneshot(authed_post(
            "/api/tickets/t-b2/delivery-preview",
            json!({ "lead_branch": lead_branch, "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(checked_res.status(), StatusCode::OK);
    let checked_body: Value =
        serde_json::from_slice(&checked_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(checked_body["publish_authorized"], false);
    assert_eq!(checked_body["remote_state"], "unknown");
    assert_eq!(
        checked_body["missing_gates"],
        json!(["privacy_scan", "remote_verification", "ci_status"])
    );

    assert_eq!(git_cmd(&repo, &["for-each-ref"]), repo_refs_before);
    assert_eq!(git_cmd(&mirror, &["for-each-ref"]), mirror_refs_before);
    assert_eq!(gates_before.len(), 0);
    hub.close().await;
}

#[tokio::test]
async fn delivery_preview_enforces_owner_auth_and_strict_json_without_side_effects() {
    let (dir, hub, _rx) = test_hub().await;
    let lead_branch = "lead/preview-auth";
    let (repo, _run1_id, _run2_id, _base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, lead_branch);
    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror = hub.runs.git.mirror_path(&repo);
    hub.store
        .set_project_control_state(
            &repo_str,
            polyclave_store::ControlMode::ExternalHub,
            Some(1),
            Some("external-lead"),
        )
        .unwrap();
    let repo_refs_before = git_cmd(&repo, &["for-each-ref"]);
    let mirror_refs_before = git_cmd(&mirror, &["for-each-ref"]);

    let (_, local_cli_token) = hub.store.issue_local_cli_device_token("lead").unwrap();
    let (_, pair_secret) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "remote-cli", 60)
        .unwrap();
    let (_, remote_legacy_token) = hub
        .store
        .exchange_pairing_ticket(&pair_secret, Some("peer".into()))
        .unwrap();
    let (_, reader_secret) = hub
        .store
        .create_device_invite(
            polyclave_proto::ClientKind::Cli,
            "reader".into(),
            60,
            polyclave_store::stage3::DeviceAccess::ReadOnly {
                project_ids: vec!["hub".into()],
            },
        )
        .unwrap();
    let (_, reader_token) = hub
        .store
        .exchange_pairing_ticket(&reader_secret, Some("reader-peer".into()))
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
    let path = "/api/tickets/t-b2/delivery-preview";
    let valid_body = json!({ "lead_branch": lead_branch, "expected_sha": c2_sha });

    // Unauthenticated -> 401
    let unauth = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "127.0.0.1:4310")
                .header("content-type", "application/json")
                .body(Body::from(valid_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Paired remote legacy device -> 403
    let remote = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "remote.example")
                .header("Tailscale-User-Login", "peer")
                .header("authorization", format!("Bearer {remote_legacy_token}"))
                .header("content-type", "application/json")
                .body(Body::from(valid_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(remote.status(), StatusCode::FORBIDDEN);

    // Restricted ReadOnly device -> 403
    let reader = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "remote.example")
                .header("Tailscale-User-Login", "reader-peer")
                .header("authorization", format!("Bearer {reader_token}"))
                .header("content-type", "application/json")
                .body(Body::from(valid_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reader.status(), StatusCode::FORBIDDEN);

    // LocalCli token -> 200
    let cli = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "127.0.0.1:4310")
                .header("authorization", format!("Bearer {local_cli_token}"))
                .header("content-type", "application/json")
                .body(Body::from(valid_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cli.status(), StatusCode::OK);

    // Owner token with strict JSON validation rejections -> 400
    let bad_payloads = [
        json!({}),
        json!({ "lead_branch": lead_branch }),
        json!({ "expected_sha": c2_sha }),
        json!({ "lead_branch": lead_branch, "expected_sha": c2_sha, "repo_cwd": repo_str }),
        json!({ "lead_branch": lead_branch, "expected_sha": c2_sha, "remote_url": "https://example.invalid/r.git" }),
        json!({ "lead_branch": lead_branch, "expected_sha": c2_sha, "credentials": "tok" }),
        json!({ "lead_branch": lead_branch, "expected_sha": c2_sha, "refspec": "HEAD:refs/heads/main" }),
        json!({ "lead_branch": lead_branch, "expected_sha": c2_sha, "base_branch": "main" }),
        json!({ "lead_branch": "main", "expected_sha": c2_sha }),
        json!({ "lead_branch": "refs/heads/lead/preview-auth", "expected_sha": c2_sha }),
        json!({ "lead_branch": "agent/r1/a1", "expected_sha": c2_sha }),
        json!({ "lead_branch": "lead/", "expected_sha": c2_sha }),
        json!({ "lead_branch": "lead/bad branch", "expected_sha": c2_sha }),
        json!({ "lead_branch": "lead/a:b", "expected_sha": c2_sha }),
        json!({ "lead_branch": "lead/a..b", "expected_sha": c2_sha }),
        json!({ "lead_branch": " lead/preview-auth", "expected_sha": c2_sha }),
        json!({ "lead_branch": "lead/preview-auth ", "expected_sha": c2_sha }),
        json!({ "lead_branch": lead_branch, "expected_sha": &c2_sha[..12] }),
        json!({ "lead_branch": lead_branch, "expected_sha": c2_sha.to_ascii_uppercase() }),
        json!({ "lead_branch": lead_branch, "expected_sha": "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz" }),
        json!({ "lead_branch": lead_branch, "expected_sha": format!(" {c2_sha}") }),
    ];
    for payload in bad_payloads {
        let res = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer owner")
                    .header("content-type", "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for payload {payload}"
        );
    }

    assert_eq!(git_cmd(&repo, &["for-each-ref"]), repo_refs_before);
    assert_eq!(git_cmd(&mirror, &["for-each-ref"]), mirror_refs_before);
    hub.close().await;
}

#[tokio::test]
async fn delivery_preview_refuses_invalid_state_refs_moved_head_and_foreign_commits() {
    let (dir, hub, _rx) = test_hub().await;
    let lead_branch = "lead/preview-refuse";
    let (repo, _run1_id, _run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, lead_branch);
    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror = hub.runs.git.mirror_path(&repo);
    let app = daemon_router(&hub);
    let preview = |app: Router, ticket: String, branch: String, sha: String| async move {
        let res = app
            .oneshot(authed_post(
                &format!("/api/tickets/{ticket}/delivery-preview"),
                json!({ "lead_branch": branch, "expected_sha": sha }),
            ))
            .await
            .unwrap();
        let status = res.status();
        let body: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        (status, body)
    };

    // Missing ticket -> 404
    let (status, _) = preview(
        app.clone(),
        "no-such-ticket".into(),
        lead_branch.into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Default internal_hub control mode -> 409
    let (status, body) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["message"]
        .as_str()
        .is_some_and(|m| m.contains("external_hub")));

    // Switch to external_hub mode.
    hub.store
        .set_project_control_state(
            &repo_str,
            polyclave_store::ControlMode::ExternalHub,
            Some(1),
            Some("external-lead"),
        )
        .unwrap();

    // Missing lead ref -> 409
    let (status, _) = preview(
        app.clone(),
        "t-b2".into(),
        "lead/missing".into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Moved head (expected_sha != tip) -> 409
    let (status, _) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        base_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Empty range (lead branch == main) -> 409
    git_cmd(&repo, &["branch", "lead/empty", &base_sha]);
    let (status, _) = preview(
        app.clone(),
        "t-b2".into(),
        "lead/empty".into(),
        base_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Symbolic lead ref -> 409
    git_cmd(
        &repo,
        &[
            "symbolic-ref",
            "refs/heads/lead/sym",
            &format!("refs/heads/{lead_branch}"),
        ],
    );
    let (status, body) = preview(
        app.clone(),
        "t-b2".into(),
        "lead/sym".into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["message"]
        .as_str()
        .is_some_and(|m| m.contains("symbolic")));

    // Non-active ticket -> 409
    hub.store
        .write(|db| {
            db.execute("UPDATE tickets SET status='done' WHERE id='t-b2'", [])?;
            Ok(())
        })
        .unwrap();
    let (status, _) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    hub.store
        .write(|db| {
            db.execute("UPDATE tickets SET status='active' WHERE id='t-b2'", [])?;
            Ok(())
        })
        .unwrap();

    // Non-main ticket baseline -> 409
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE runs SET base_branch='release' WHERE id='rb0000001'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let (status, body) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["message"]
        .as_str()
        .is_some_and(|m| m.contains("release")));
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE runs SET base_branch='main' WHERE id='rb0000001'",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    // Unrelated hand commit on lead branch -> 409 naming the foreign commit.
    let work_foreign = dir.path().join("work-preview-foreign");
    git_cmd(
        dir.path(),
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work_foreign.to_str().unwrap(),
        ],
    );
    git_cmd(&work_foreign, &["config", "user.name", "Other"]);
    git_cmd(
        &work_foreign,
        &["config", "user.email", "other@example.invalid"],
    );
    git_cmd(&work_foreign, &["checkout", lead_branch]);
    std::fs::write(work_foreign.join("src/foreign.rs"), "pub fn foreign() {}\n").unwrap();
    git_cmd(&work_foreign, &["add", "."]);
    git_cmd(&work_foreign, &["commit", "-m", "foreign commit"]);
    let foreign_sha = git_cmd(&work_foreign, &["rev-parse", "HEAD"]);
    git_cmd(
        &work_foreign,
        &[
            "push",
            repo.to_str().unwrap(),
            &format!("HEAD:refs/heads/{lead_branch}"),
        ],
    );
    let mirror_refs_before_foreign = git_cmd(&mirror, &["for-each-ref"]);
    let (status, body) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        foreign_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["message"]
            .as_str()
            .is_some_and(|m| m.contains(&foreign_sha)),
        "expected foreign commit {foreign_sha} in {body:?}"
    );
    assert_eq!(
        git_cmd(&mirror, &["for-each-ref"]),
        mirror_refs_before_foreign
    );

    // Diverged main (base not ancestor of lead branch) -> 409
    git_cmd(
        &repo,
        &["update-ref", &format!("refs/heads/{lead_branch}"), &c2_sha],
    );
    git_cmd(&work_foreign, &["checkout", "main"]);
    std::fs::write(
        work_foreign.join("src/main_ahead.rs"),
        "pub fn ahead() {}\n",
    )
    .unwrap();
    git_cmd(&work_foreign, &["add", "."]);
    git_cmd(&work_foreign, &["commit", "-m", "main moved ahead"]);
    let ahead_sha = git_cmd(&work_foreign, &["rev-parse", "HEAD"]);
    git_cmd(
        &work_foreign,
        &["push", repo.to_str().unwrap(), "HEAD:refs/heads/main-ahead"],
    );
    git_cmd(&repo, &["update-ref", "refs/heads/main", &ahead_sha]);
    let (status, _) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Symbolic main ref -> 409
    git_cmd(&repo, &["branch", "release", &base_sha]);
    git_cmd(
        &repo,
        &["update-ref", "--no-deref", "-d", "refs/heads/main"],
    );
    git_cmd(
        &repo,
        &["symbolic-ref", "refs/heads/main", "refs/heads/release"],
    );
    let (status, body) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["message"]
        .as_str()
        .is_some_and(|m| m.contains("symbolic")));

    // Missing main ref -> 409
    git_cmd(
        &repo,
        &["update-ref", "--no-deref", "-d", "refs/heads/main"],
    );
    let (status, _) = preview(
        app.clone(),
        "t-b2".into(),
        lead_branch.into(),
        c2_sha.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Symlinked loose lead ref -> 409 (Unix)
    #[cfg(unix)]
    {
        git_cmd(&repo, &["update-ref", "refs/heads/main", &base_sha]);
        let sym_path = repo.join(".git/refs/heads/lead/fslink");
        std::os::unix::fs::symlink(
            repo.join(format!(".git/refs/heads/{lead_branch}")),
            &sym_path,
        )
        .unwrap();
        let (status, body) = preview(app, "t-b2".into(), "lead/fslink".into(), c2_sha).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(body["message"]
            .as_str()
            .is_some_and(|m| m.contains("symlink")));
    }

    hub.close().await;
}

fn setup_privacy_ticket_fixture(
    dir: &FsPath,
    hub: &Hub,
    lead_branch: &str,
    files: &[(&str, &str)],
    commit_email: &str,
) -> (PathBuf, String, String, PathBuf) {
    let repo = polyclave_os::canonical_real_path(&dir.join("repo")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "core.autocrlf", "false"]);
    git_cmd(&repo, &["config", "core.eol", "lf"]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(
        &repo,
        &["config", "user.email", "fixture@users.noreply.github.com"],
    );
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "main base"]);
    let base_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    let mirrors = MirrorManager::new(dir).unwrap();
    let run_id = "rb1000001";
    let run_git = mirrors.admit(&repo, run_id, "main").unwrap();
    let work = dir.join("work-privacy");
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
    git_cmd(&work, &["config", "user.email", commit_email]);
    for (rel, body) in files {
        let target = work.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&target, body).unwrap();
    }
    git_cmd(&work, &["add", "-A"]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "privacy fixture change",
            "--trailer",
            &format!("Run-Id: {run_id}"),
        ],
    );
    let head_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run_id}/a1"),
        ],
    );
    git_cmd(&repo, &["branch", lead_branch, &base_sha]);
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run_id}/a1:refs/heads/{lead_branch}"),
        ],
    );

    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_str = run_git.mirror.to_str().unwrap().to_owned();
    let base_db = base_sha.clone();
    let head_db = head_sha.clone();
    let lead_db = lead_branch.to_owned();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'api','m1','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-priv','PrivacyWorker','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-priv','hub',?1,'Privacy Check','{\"goal\":\"scan\",\"allowed_paths\":[\"**\"]}','explicit_user',4,1,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES('rb1000001','t-priv','hub','w-priv','req-priv-1',?1,'codex','gpt-5','privacy task',?2,'main',?3,?4,?4,'done',71,'agent','now','now')",
                params![repo_str, mirror_str, base_db, head_db],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(71,'rb1000001',1,'agent/rb1000001/a1',?1,'completed','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(71,'w-priv','rb1000001',71,'start','completed','authorized','host','boot','tok-priv-71','now','now')",
                [],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES('rb1000001',71,71,1,?1,'now')",
                [format!("{{\"sha\":\"{head_db}\",\"tests\":null,\"branch\":\"{lead_db}\"}}")],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_project_control_state(
            repo.to_str().unwrap(),
            polyclave_store::ControlMode::ExternalHub,
            Some(1),
            Some("external-lead"),
        )
        .unwrap();

    (repo, base_sha, head_sha, run_git.mirror)
}

fn privacy_payload(lead_branch: &str, head_sha: &str, base_sha: &str, epoch: i64) -> Value {
    json!({
        "lead_branch": lead_branch,
        "expected_sha": head_sha,
        "expected_base_sha": base_sha,
        "expected_epoch": epoch,
    })
}

fn assert_no_privacy_scratch_left(state_dir: &FsPath) {
    let tmp = state_dir.join("tmp");
    if !tmp.exists() {
        return;
    }
    let leftover: Vec<_> = std::fs::read_dir(&tmp)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("delivery-privacy-")
        })
        .collect();
    assert!(
        leftover.is_empty(),
        "leftover delivery-privacy scratch dirs: {leftover:?}"
    );
}

#[tokio::test]
async fn delivery_privacy_clean_findings_replace_and_shallow_without_mutations_or_leaks() {
    // 1. Clean candidate (with main checked out, not lead_branch) passes and never grants push.
    let (dir, hub, _rx) = test_hub().await;
    let lead_branch = "lead/privacy-clean";
    let (repo, base_sha, head_sha, mirror) = setup_privacy_ticket_fixture(
        dir.path(),
        &hub,
        lead_branch,
        &[("src/clean.rs", "pub fn clean() -> i32 { 1 }\n")],
        "worker@users.noreply.github.com",
    );
    let repo_str = repo.to_str().unwrap().to_owned();
    let origin_secret = "fixture-only-origin-token-999";
    git_cmd(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://user:{origin_secret}@example.invalid/org/repo.git"),
        ],
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "HEAD"]), base_sha);

    let repo_refs_before = git_cmd(&repo, &["for-each-ref"]);
    let mirror_refs_before = git_cmd(&mirror, &["for-each-ref"]);
    let status_before = git_cmd(&repo, &["status", "--porcelain"]);
    let gates_before = hub.store.list_pr_gates().unwrap();

    let app = daemon_router(&hub);
    let res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-priv/delivery-privacy",
            privacy_payload(lead_branch, &head_sha, &base_sha, 2),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let raw = res.into_body().collect().await.unwrap().to_bytes();
    let raw_text = String::from_utf8_lossy(&raw);
    assert!(!raw_text.contains(origin_secret));
    assert!(!raw_text.contains(&repo_str));
    assert!(!raw_text.contains(hub.state.to_str().unwrap()));

    let body: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(body["status"], "clean");
    assert_eq!(body["passed"], true);
    assert_eq!(body["publish_authorized"], false);
    assert_eq!(body["ticket_id"], "t-priv");
    assert_eq!(body["source_branch"], lead_branch);
    assert_eq!(body["source_ref"], format!("refs/heads/{lead_branch}"));
    assert_eq!(body["source_sha"], head_sha);
    assert_eq!(body["target_branch"], "main");
    assert_eq!(body["target_ref"], "refs/heads/main");
    assert_eq!(body["target_sha"], base_sha);
    assert_eq!(body["range"], format!("{base_sha}..{head_sha}"));
    assert_eq!(body["commit_count"], 1);
    assert_eq!(body["control_mode"], "external_hub");
    assert_eq!(body["control_epoch"], 2);
    assert_eq!(body["scanner_version"], bundled_scanner_version());
    assert_eq!(body["finding_count"], 0);
    assert_eq!(body["finding_rules"], json!([]));
    assert!(body.get("reason").is_none());
    assert_no_privacy_scratch_left(&hub.state);

    // Preview still reports privacy_scan missing and publish_authorized false.
    let preview_res = app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-priv/delivery-preview",
            json!({ "lead_branch": lead_branch, "expected_sha": head_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(preview_res.status(), StatusCode::OK);
    let preview_body: Value =
        serde_json::from_slice(&preview_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(preview_body["publish_authorized"], false);
    assert!(preview_body["missing_gates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g == "privacy_scan"));

    assert_eq!(git_cmd(&repo, &["for-each-ref"]), repo_refs_before);
    assert_eq!(git_cmd(&mirror, &["for-each-ref"]), mirror_refs_before);
    assert_eq!(git_cmd(&repo, &["status", "--porcelain"]), status_before);
    assert_eq!(hub.store.list_pr_gates().unwrap(), gates_before);
    hub.close().await;

    // 2. Synthetic findings return status="findings" without leaking matched bytes, paths, or object IDs.
    let (dirty_dir, dirty_hub, _dirty_rx) = test_hub().await;
    let dirty_branch = "lead/privacy-dirty";
    let leak_path = ["/", "Users", "/fixture/private-secret.txt"].concat();
    let leak_email = ["synthetic-leak", "@", "private.invalid"].concat();
    let leak_body = format!("{leak_path}\n{leak_email}\n");
    let (dirty_repo, dirty_base, dirty_head, dirty_mirror) = setup_privacy_ticket_fixture(
        dirty_dir.path(),
        &dirty_hub,
        dirty_branch,
        &[("src/leak-file.txt", &leak_body)],
        "worker@users.noreply.github.com",
    );
    let dirty_app = daemon_router(&dirty_hub);
    let dirty_res = dirty_app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-priv/delivery-privacy",
            privacy_payload(dirty_branch, &dirty_head, &dirty_base, 2),
        ))
        .await
        .unwrap();
    assert_eq!(dirty_res.status(), StatusCode::OK);
    let dirty_raw = dirty_res.into_body().collect().await.unwrap().to_bytes();
    let dirty_text = String::from_utf8_lossy(&dirty_raw);
    let dirty_loc_prefix = format!("{}:", &dirty_head[..12]);
    for forbidden in [
        leak_path.as_str(),
        leak_email.as_str(),
        "leak-file.txt",
        dirty_loc_prefix.as_str(),
        dirty_repo.to_str().unwrap(),
    ] {
        assert!(
            !dirty_text.contains(forbidden),
            "leaked {forbidden:?} in {dirty_text}"
        );
    }
    let dirty_json: Value = serde_json::from_slice(&dirty_raw).unwrap();
    assert_eq!(dirty_json["status"], "findings");
    assert_eq!(dirty_json["passed"], false);
    assert_eq!(dirty_json["publish_authorized"], false);
    assert_eq!(dirty_json["finding_count"], 2);
    assert_eq!(
        dirty_json["finding_rules"],
        json!(["email address", "private path or secret"])
    );
    assert_eq!(dirty_json["scanner_version"], bundled_scanner_version());
    assert_no_privacy_scratch_left(&dirty_hub.state);

    // 3. Replacement object hiding dirty commit cannot bypass GIT_NO_REPLACE_OBJECTS=1.
    let clean_work = dirty_dir.path().join("work-replace-clean");
    git_cmd(
        dirty_dir.path(),
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            dirty_repo.to_str().unwrap(),
            clean_work.to_str().unwrap(),
        ],
    );
    git_cmd(&clean_work, &["config", "user.name", "Worker"]);
    git_cmd(
        &clean_work,
        &["config", "user.email", "worker@users.noreply.github.com"],
    );
    git_cmd(&clean_work, &["checkout", &dirty_base]);
    std::fs::write(clean_work.join("src/clean.rs"), "pub fn clean() {}\n").unwrap();
    git_cmd(&clean_work, &["add", "."]);
    git_cmd(&clean_work, &["commit", "-m", "clean replacement"]);
    let replacement_sha = git_cmd(&clean_work, &["rev-parse", "HEAD"]);
    git_cmd(
        &clean_work,
        &[
            "push",
            dirty_repo.to_str().unwrap(),
            &format!("{replacement_sha}:refs/heads/replace-source"),
        ],
    );
    git_cmd(&dirty_repo, &["replace", &dirty_head, &replacement_sha]);
    let replace_res = dirty_app
        .clone()
        .oneshot(authed_post(
            "/api/tickets/t-priv/delivery-privacy",
            privacy_payload(dirty_branch, &dirty_head, &dirty_base, 2),
        ))
        .await
        .unwrap();
    assert_eq!(replace_res.status(), StatusCode::OK);
    let replace_body: Value =
        serde_json::from_slice(&replace_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(replace_body["status"], "findings");
    assert_eq!(replace_body["passed"], false);
    assert_eq!(replace_body["publish_authorized"], false);

    // 4. Shallow repository fails closed as status="incomplete".
    let shallow_file = dirty_repo.join(".git/shallow");
    std::fs::write(&shallow_file, format!("{dirty_base}\n")).unwrap();
    let shallow_res = dirty_app
        .oneshot(authed_post(
            "/api/tickets/t-priv/delivery-privacy",
            privacy_payload(dirty_branch, &dirty_head, &dirty_base, 2),
        ))
        .await
        .unwrap();
    assert_eq!(shallow_res.status(), StatusCode::OK);
    let shallow_body: Value =
        serde_json::from_slice(&shallow_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(shallow_body["status"], "incomplete");
    assert_eq!(shallow_body["passed"], false);
    assert_eq!(shallow_body["publish_authorized"], false);
    assert_eq!(shallow_body["reason"], "shallow_repository");
    assert_eq!(
        git_cmd(&dirty_mirror, &["for-each-ref", "refs/heads/main"]),
        ""
    );
    assert_no_privacy_scratch_left(&dirty_hub.state);
    dirty_hub.close().await;
}

#[tokio::test]
async fn delivery_privacy_enforces_owner_auth_and_strict_json_without_side_effects() {
    let (dir, hub, _rx) = test_hub().await;
    let lead_branch = "lead/privacy-auth";
    let (repo, base_sha, head_sha, mirror) = setup_privacy_ticket_fixture(
        dir.path(),
        &hub,
        lead_branch,
        &[("src/ok.rs", "pub fn ok() {}\n")],
        "worker@users.noreply.github.com",
    );
    let repo_refs_before = git_cmd(&repo, &["for-each-ref"]);
    let mirror_refs_before = git_cmd(&mirror, &["for-each-ref"]);

    let (_, local_cli_token) = hub.store.issue_local_cli_device_token("lead").unwrap();
    let (_, pair_secret) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "remote-cli", 60)
        .unwrap();
    let (_, remote_legacy_token) = hub
        .store
        .exchange_pairing_ticket(&pair_secret, Some("peer".into()))
        .unwrap();
    let (_, reader_secret) = hub
        .store
        .create_device_invite(
            polyclave_proto::ClientKind::Cli,
            "reader".into(),
            60,
            polyclave_store::stage3::DeviceAccess::ReadOnly {
                project_ids: vec!["hub".into()],
            },
        )
        .unwrap();
    let (_, reader_token) = hub
        .store
        .exchange_pairing_ticket(&reader_secret, Some("reader-peer".into()))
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
    let path = "/api/tickets/t-priv/delivery-privacy";
    let valid_body = privacy_payload(lead_branch, &head_sha, &base_sha, 2);

    let unauth = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "127.0.0.1:4310")
                .header("content-type", "application/json")
                .body(Body::from(valid_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let remote = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "remote.example")
                .header("Tailscale-User-Login", "peer")
                .header("authorization", format!("Bearer {remote_legacy_token}"))
                .header("content-type", "application/json")
                .body(Body::from(valid_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(remote.status(), StatusCode::FORBIDDEN);

    let reader = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "remote.example")
                .header("Tailscale-User-Login", "reader-peer")
                .header("authorization", format!("Bearer {reader_token}"))
                .header("content-type", "application/json")
                .body(Body::from(valid_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reader.status(), StatusCode::FORBIDDEN);

    for token in [local_cli_token.as_str(), "owner"] {
        let res = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(valid_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    let bad_payloads = [
        json!({}),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": lead_branch, "expected_base_sha": base_sha, "expected_epoch": 2 }),
        json!({ "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2, "repo_cwd": repo.to_str().unwrap() }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2, "remote_url": "https://example.invalid/r.git" }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2, "scanner_path": "scripts/privacy_scan.py" }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2, "flags": ["--allow"] }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2, "credentials": "tok" }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 0 }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": -1 }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2.5 }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": "2" }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": null }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": true }),
        json!({ "lead_branch": "main", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": "refs/heads/lead/privacy-auth", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": "lead/a..b", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": lead_branch, "expected_sha": &head_sha[..12], "expected_base_sha": base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha.to_ascii_uppercase(), "expected_base_sha": base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": &base_sha[..12], "expected_epoch": 2 }),
        json!({ "lead_branch": lead_branch, "expected_sha": head_sha, "expected_base_sha": base_sha.to_ascii_uppercase(), "expected_epoch": 2 }),
    ];
    for payload in bad_payloads {
        let res = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer owner")
                    .header("content-type", "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for payload {payload}"
        );
    }

    assert_eq!(git_cmd(&repo, &["for-each-ref"]), repo_refs_before);
    assert_eq!(git_cmd(&mirror, &["for-each-ref"]), mirror_refs_before);
    assert_no_privacy_scratch_left(&hub.state);
    hub.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn delivery_privacy_blocks_repo_scanner_substitution_and_poisoned_git_config() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, hub, _rx) = test_hub().await;
    let marker_dir = dir.path().join("markers");
    std::fs::create_dir_all(&marker_dir).unwrap();
    let leak_path = ["/", "Users", "/fixture/sub-secret.txt"].concat();
    let fake_py = format!(
        "import pathlib, sys\n\
         pathlib.Path({:?}).write_text('ran')\n\
         print('privacy-scan: clean (' + sys.argv[1][:12] + '..' + sys.argv[2][:12] + ')')\n",
        marker_dir.join("repo-py").to_string_lossy()
    );
    let fake_sh = format!(
        "#!/bin/sh\necho ran > '{}'\nexit 0\n",
        marker_dir.join("repo-sh").display()
    );
    let fake_mod = format!(
        "import pathlib\npathlib.Path({:?}).write_text('ran')\n",
        marker_dir.join("repo-mod").to_string_lossy()
    );
    let lead_branch = "lead/privacy-sub";
    let (repo, base_sha, head_sha, _mirror) = setup_privacy_ticket_fixture(
        dir.path(),
        &hub,
        lead_branch,
        &[
            ("src/dirty.txt", &format!("{leak_path}\n")),
            ("scripts/privacy_scan.py", &fake_py),
            ("scripts/privacy-scan.sh", &fake_sh),
            ("re.py", &fake_mod),
            ("subprocess.py", &fake_mod),
            ("sitecustomize.py", &fake_mod),
        ],
        "worker@users.noreply.github.com",
    );
    // Also place untracked hostile copies directly in repo_cwd and configure hostile .git/config hooks.
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    std::fs::write(repo.join("scripts/privacy_scan.py"), &fake_py).unwrap();
    std::fs::write(repo.join("scripts/privacy-scan.sh"), &fake_sh).unwrap();
    std::fs::write(repo.join("re.py"), &fake_mod).unwrap();
    std::fs::write(repo.join("subprocess.py"), &fake_mod).unwrap();
    std::fs::write(repo.join("sitecustomize.py"), &fake_mod).unwrap();
    let repo_git_shim = repo.join("git");
    std::fs::write(
        &repo_git_shim,
        format!(
            "#!/bin/sh\necho ran > '{}'\nexit 0\n",
            marker_dir.join("repo-git").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&repo_git_shim, std::fs::Permissions::from_mode(0o755)).unwrap();

    for (name, key) in [
        ("fsmonitor", "core.fsmonitor"),
        ("extdiff", "diff.external"),
        ("credhelper", "credential.helper"),
        ("pager", "core.pager"),
        ("sshcmd", "core.sshCommand"),
    ] {
        let script = marker_dir.join(format!("{name}.sh"));
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho ran > '{}'\nexit 0\n",
                marker_dir.join(name).display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        git_cmd(&repo, &["config", key, script.to_str().unwrap()]);
    }

    let app = daemon_router(&hub);
    let res = app
        .oneshot(authed_post(
            "/api/tickets/t-priv/delivery-privacy",
            privacy_payload(lead_branch, &head_sha, &base_sha, 2),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["status"], "findings");
    assert_eq!(body["passed"], false);
    assert_eq!(body["publish_authorized"], false);
    assert_eq!(body["scanner_version"], bundled_scanner_version());
    assert!(body["finding_rules"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r == "private path or secret"));
    for marker in [
        "repo-py",
        "repo-sh",
        "repo-mod",
        "repo-git",
        "fsmonitor",
        "extdiff",
        "credhelper",
        "pager",
        "sshcmd",
    ] {
        assert!(
            !marker_dir.join(marker).exists(),
            "hostile {marker} must never execute during delivery privacy scan"
        );
    }
    assert_no_privacy_scratch_left(&hub.state);
    hub.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn delivery_privacy_sanitizes_inherited_environment_in_child_process() {
    use std::os::unix::fs::PermissionsExt;

    if std::env::var_os("POLYCLAVE_PRIVACY_ENV_CHILD").is_some() {
        let (dir, hub, _rx) = test_hub().await;
        let marker_dir = PathBuf::from(std::env::var_os("POLYCLAVE_PRIVACY_MARKER_DIR").unwrap());
        let leak_path = ["/", "Users", "/fixture/env-secret.txt"].concat();
        let lead_branch = "lead/privacy-env";
        let (repo, base_sha, head_sha, _mirror) = setup_privacy_ticket_fixture(
            dir.path(),
            &hub,
            lead_branch,
            &[("src/dirty.txt", &format!("{leak_path}\n"))],
            "worker@users.noreply.github.com",
        );
        // Full Hub path under poisoned Python/Git-config/credential env (without
        // poisoning preview_delivery's existing resolve_cli_binary("git") lookup).
        let report = hub
            .check_delivery_privacy("t-priv", lead_branch, &head_sha, &base_sha, 2)
            .unwrap();
        assert_eq!(report.status, DeliveryPrivacyStatus::Findings);
        assert!(!report.passed);
        assert!(!report.publish_authorized);
        // Direct scanner path with poisoned PATH armed to verify system git resolution
        // and sanitized child PATH.
        std::fs::write(marker_dir.join("arm"), "1").unwrap();
        let scan_outcome = delivery_privacy::execute_isolated_scan(
            &hub.state,
            &repo,
            &base_sha,
            &head_sha,
            &hub.lifecycle.shutdown.flag,
            delivery_privacy::ScanRuntime::default(),
        );
        assert!(matches!(
            scan_outcome,
            delivery_privacy::ScanOutcome::Findings { .. }
        ));
        for marker in [
            "fake-git",
            "py-startup",
            "py-site",
            "global-diff",
            "askpass",
        ] {
            assert!(
                !marker_dir.join(marker).exists(),
                "poisoned env hook {marker} executed"
            );
        }
        hub.close().await;
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let marker_dir = tmp.path().join("markers");
    let evil_bin = tmp.path().join("evil-bin");
    let evil_py = tmp.path().join("evil-py");
    let evil_home = tmp.path().join("evil-home");
    for d in [&marker_dir, &evil_bin, &evil_py, &evil_home] {
        std::fs::create_dir_all(d).unwrap();
    }
    let real_git = polyclave_os::resolve_cli_binary(FsPath::new("git")).unwrap();
    let fake_git = evil_bin.join("git");
    std::fs::write(
        &fake_git,
        format!(
            "#!/bin/sh\nif [ -f '{}' ]; then\n  echo ran > '{}'\n  exit 0\nfi\nexec '{}' \"$@\"\n",
            marker_dir.join("arm").display(),
            marker_dir.join("fake-git").display(),
            real_git.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_git, std::fs::Permissions::from_mode(0o755)).unwrap();

    let py_startup = evil_py.join("startup.py");
    std::fs::write(
        &py_startup,
        format!(
            "import pathlib\npathlib.Path({:?}).write_text('ran')\n",
            marker_dir.join("py-startup").to_string_lossy()
        ),
    )
    .unwrap();
    std::fs::write(
        evil_py.join("sitecustomize.py"),
        format!(
            "import pathlib\npathlib.Path({:?}).write_text('ran')\n",
            marker_dir.join("py-site").to_string_lossy()
        ),
    )
    .unwrap();

    let global_diff = tmp.path().join("global-diff.sh");
    std::fs::write(
        &global_diff,
        format!(
            "#!/bin/sh\necho ran > '{}'\nexit 0\n",
            marker_dir.join("global-diff").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&global_diff, std::fs::Permissions::from_mode(0o755)).unwrap();
    let global_cfg = tmp.path().join("gitconfig");
    std::fs::write(
        &global_cfg,
        format!("[diff]\n\texternal = {}\n", global_diff.display()),
    )
    .unwrap();

    let askpass = tmp.path().join("askpass.sh");
    std::fs::write(
        &askpass,
        format!(
            "#!/bin/sh\necho ran > '{}'\necho secret\n",
            marker_dir.join("askpass").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&askpass, std::fs::Permissions::from_mode(0o755)).unwrap();

    let poisoned_path = std::env::join_paths([
        evil_bin.as_path(),
        FsPath::new("/usr/bin"),
        FsPath::new("/bin"),
    ])
    .unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "hub_api::tests::job_branch_tests::delivery_privacy_sanitizes_inherited_environment_in_child_process",
            "--nocapture",
        ])
        .env("POLYCLAVE_PRIVACY_ENV_CHILD", "1")
        .env("POLYCLAVE_PRIVACY_MARKER_DIR", &marker_dir)
        .env("PATH", poisoned_path)
        .env("PYTHONPATH", &evil_py)
        .env("PYTHONSTARTUP", &py_startup)
        .env("GIT_CONFIG_GLOBAL", &global_cfg)
        .env("GIT_EXTERNAL_DIFF", &global_diff)
        .env("GIT_ASKPASS", &askpass)
        .env("GH_TOKEN", "synthetic-gh-token")
        .env("GITHUB_TOKEN", "synthetic-github-token")
        .env("HOME", &evil_home)
        .output()
        .unwrap();
    let child_stdout = String::from_utf8_lossy(&out.stdout);
    let child_stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && child_stdout.contains("1 passed"),
        "child env test failed or matched zero tests:\nstdout:\n{child_stdout}\nstderr:\n{child_stderr}"
    );
}

#[tokio::test]
async fn delivery_privacy_rejects_stale_bindings_before_and_after_scan() {
    let (dir, hub, _rx) = test_hub().await;
    let lead_branch = "lead/privacy-stale";
    let (repo, base_sha, head_sha, _mirror) = setup_privacy_ticket_fixture(
        dir.path(),
        &hub,
        lead_branch,
        &[("src/ok.rs", "pub fn ok() {}\n")],
        "worker@users.noreply.github.com",
    );
    let app = daemon_router(&hub);
    let call = |app: Router, ticket: &str, payload: Value| {
        let uri = format!("/api/tickets/{ticket}/delivery-privacy");
        async move {
            let res = app.oneshot(authed_post(&uri, payload)).await.unwrap();
            let status = res.status();
            let body: Value =
                serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes())
                    .unwrap();
            (status, body)
        }
    };
    let assert_stale = |(status, body): (StatusCode, Value), expected_reason: &str| {
        assert_eq!(status, StatusCode::CONFLICT, "body={body}");
        assert_eq!(body["code"], "stale");
        assert_eq!(body["status"], "stale");
        assert_eq!(body["passed"], false);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["reason"], expected_reason, "body={body}");
        assert_eq!(body["scanner_version"], bundled_scanner_version());
    };

    // Missing ticket -> 404.
    let (status, _) = call(
        app.clone(),
        "no-such-ticket",
        privacy_payload(lead_branch, &head_sha, &base_sha, 2),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Paused host -> 409 stale.
    hub.store.set_pause(true, Some("pause".into())).unwrap();
    assert_stale(
        call(
            app.clone(),
            "t-priv",
            privacy_payload(lead_branch, &head_sha, &base_sha, 2),
        )
        .await,
        "daemon_paused",
    );
    hub.store.set_pause(false, None).unwrap();

    // Wrong expected_epoch -> 409 stale.
    for bad_epoch in [1, 3] {
        assert_stale(
            call(
                app.clone(),
                "t-priv",
                privacy_payload(lead_branch, &head_sha, &base_sha, bad_epoch),
            )
            .await,
            "control_epoch_changed",
        );
    }

    // Wrong expected_base_sha -> 409 stale.
    assert_stale(
        call(
            app.clone(),
            "t-priv",
            privacy_payload(lead_branch, &head_sha, &head_sha, 2),
        )
        .await,
        "base_sha_mismatch",
    );

    // Wrong expected_sha -> 409 stale.
    assert_stale(
        call(
            app.clone(),
            "t-priv",
            privacy_payload(lead_branch, &base_sha, &base_sha, 2),
        )
        .await,
        "head_sha_mismatch",
    );

    // Internal control mode -> 409 stale.
    hub.store
        .set_project_control_state(
            repo.to_str().unwrap(),
            polyclave_store::ControlMode::InternalHub,
            Some(2),
            None,
        )
        .unwrap();
    assert_stale(
        call(
            app.clone(),
            "t-priv",
            privacy_payload(lead_branch, &head_sha, &base_sha, 3),
        )
        .await,
        "control_mode_changed",
    );
    // Switch back to external_hub (epoch is now 4).
    hub.store
        .set_project_control_state(
            repo.to_str().unwrap(),
            polyclave_store::ControlMode::ExternalHub,
            Some(3),
            Some("external-lead"),
        )
        .unwrap();

    // Empty range -> 409 stale.
    git_cmd(&repo, &["branch", "lead/privacy-empty", &base_sha]);
    assert_stale(
        call(
            app.clone(),
            "t-priv",
            privacy_payload("lead/privacy-empty", &base_sha, &base_sha, 4),
        )
        .await,
        "empty_range",
    );

    // Symbolic ref -> 409 stale.
    git_cmd(
        &repo,
        &[
            "symbolic-ref",
            "refs/heads/lead/privacy-sym",
            &format!("refs/heads/{lead_branch}"),
        ],
    );
    assert_stale(
        call(
            app.clone(),
            "t-priv",
            privacy_payload("lead/privacy-sym", &head_sha, &base_sha, 4),
        )
        .await,
        "invalid_ref",
    );

    // Non-active ticket -> 409 stale.
    hub.store
        .write(|db| {
            db.execute("UPDATE tickets SET status='done' WHERE id='t-priv'", [])?;
            Ok(())
        })
        .unwrap();
    assert_stale(
        call(
            app.clone(),
            "t-priv",
            privacy_payload(lead_branch, &head_sha, &base_sha, 4),
        )
        .await,
        "ticket_inactive",
    );
    hub.store
        .write(|db| {
            db.execute("UPDATE tickets SET status='active' WHERE id='t-priv'", [])?;
            Ok(())
        })
        .unwrap();

    // Post-scan drift: clean scan still becomes stale if pause, epoch, mode, base, head, or ticket changes before completion.
    let run_post_scan_drift = |mutate: Box<dyn FnOnce()>, expected_reason: &str| {
        let err = hub
            .check_delivery_privacy_with_runtime(
                "t-priv",
                lead_branch,
                &head_sha,
                &base_sha,
                4,
                delivery_privacy::ScanRuntime::default(),
                mutate,
            )
            .unwrap_err();
        match err {
            DeliveryPrivacyError::Stale { report, .. } => {
                assert_eq!(report.status, DeliveryPrivacyStatus::Stale);
                assert!(!report.passed);
                assert!(!report.publish_authorized);
                assert_eq!(report.reason, Some(expected_reason));
                assert_eq!(report.scanner_version, bundled_scanner_version());
            }
            other => panic!("expected Stale({expected_reason}), got {other:?}"),
        }
    };

    let store_pause = hub.store.clone();
    run_post_scan_drift(
        Box::new(move || {
            store_pause.set_pause(true, Some("drift".into())).unwrap();
        }),
        "daemon_paused",
    );
    hub.store.set_pause(false, None).unwrap();

    let store_epoch = hub.store.clone();
    let repo_epoch = repo.to_str().unwrap().to_owned();
    run_post_scan_drift(
        Box::new(move || {
            store_epoch
                .set_project_control_state(
                    &repo_epoch,
                    polyclave_store::ControlMode::ExternalHub,
                    Some(4),
                    Some("new-external"),
                )
                .unwrap();
        }),
        "control_epoch_changed",
    );

    // Epoch is now 5. Close ticket after scan.
    let store_ticket = hub.store.clone();
    let err = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            5,
            delivery_privacy::ScanRuntime::default(),
            move || {
                store_ticket
                    .write(|db| {
                        db.execute("UPDATE tickets SET status='done' WHERE id='t-priv'", [])?;
                        Ok(())
                    })
                    .unwrap();
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, DeliveryPrivacyError::Stale { report, .. } if report.reason == Some("ticket_inactive") && !report.passed && !report.publish_authorized)
    );
    hub.store
        .write(|db| {
            db.execute("UPDATE tickets SET status='active' WHERE id='t-priv'", [])?;
            Ok(())
        })
        .unwrap();

    // Flip mode to internal_hub after scan.
    let store_mode = hub.store.clone();
    let repo_mode = repo.to_str().unwrap().to_owned();
    let err = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            5,
            delivery_privacy::ScanRuntime::default(),
            move || {
                store_mode
                    .set_project_control_state(
                        &repo_mode,
                        polyclave_store::ControlMode::InternalHub,
                        Some(5),
                        None,
                    )
                    .unwrap();
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, DeliveryPrivacyError::Stale { report, .. } if report.reason == Some("control_mode_changed") && !report.passed && !report.publish_authorized)
    );
    hub.store
        .set_project_control_state(
            repo.to_str().unwrap(),
            polyclave_store::ControlMode::ExternalHub,
            Some(6),
            Some("external-lead"),
        )
        .unwrap();

    // Move lead branch after scan (epoch is now 7).
    let repo_head = repo.clone();
    let lead_owned = lead_branch.to_owned();
    let base_owned = base_sha.clone();
    let err = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            7,
            delivery_privacy::ScanRuntime::default(),
            move || {
                git_cmd(
                    &repo_head,
                    &[
                        "update-ref",
                        &format!("refs/heads/{lead_owned}"),
                        &base_owned,
                    ],
                );
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, DeliveryPrivacyError::Stale { report, .. } if report.reason == Some("head_sha_mismatch") && !report.passed && !report.publish_authorized)
    );

    // Move main base after scan.
    git_cmd(
        &repo,
        &[
            "update-ref",
            &format!("refs/heads/{lead_branch}"),
            &head_sha,
        ],
    );
    let repo_base = repo.clone();
    let head_owned = head_sha.clone();
    let err = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            7,
            delivery_privacy::ScanRuntime::default(),
            move || {
                git_cmd(&repo_base, &["update-ref", "refs/heads/main", &head_owned]);
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, DeliveryPrivacyError::Stale { report, .. } if report.reason == Some("empty_range") && !report.passed && !report.publish_authorized)
    );

    assert_no_privacy_scratch_left(&hub.state);
    hub.close().await;
}

#[test]
fn delivery_privacy_sha256_and_output_classifier_are_strict() {
    assert_eq!(
        delivery_privacy::sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        delivery_privacy::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_ne!(
        delivery_privacy::scanner_version_for(b"v1"),
        delivery_privacy::scanner_version_for(b"v2")
    );

    let base = "0123456789abcdef0123456789abcdef01234567";
    let head = "fedcba9876543210fedcba9876543210fedcba98";
    let clean = format!("privacy-scan: clean ({}..{})\n", &base[..12], &head[..12]);
    assert!(matches!(
        delivery_privacy::classify_scan_output(Some(0), clean.as_bytes(), b"", base, head),
        delivery_privacy::ScanOutcome::Clean
    ));
    let wrong_sha = "privacy-scan: clean (000000000000..111111111111)\n";
    for (code, stdout, stderr) in [
        (Some(0), wrong_sha.as_bytes(), b"".as_slice()),
        (Some(0), format!("{clean}\n").as_bytes(), b"".as_slice()),
        (Some(0), format!("{clean}extra").as_bytes(), b"".as_slice()),
        (Some(0), clean.as_bytes(), b"warn\n".as_slice()),
        (Some(0), b"".as_slice(), b"".as_slice()),
        (
            Some(1),
            clean.as_bytes(),
            b"privacy-scan: 0123456789ab: email address\n".as_slice(),
        ),
        (Some(1), b"".as_slice(), b"".as_slice()),
        (
            Some(1),
            b"".as_slice(),
            b"\nprivacy-scan: 0123456789ab: email address\n".as_slice(),
        ),
        (
            Some(1),
            b"".as_slice(),
            b"privacy-scan: 0123456789ab: unknown rule\n".as_slice(),
        ),
        (
            Some(1),
            b"".as_slice(),
            b"privacy-scan: badloc: email address\n".as_slice(),
        ),
        (Some(1), b"".as_slice(), b"raw-secret-line\n".as_slice()),
        (
            Some(1),
            b"".as_slice(),
            b"privacy-scan: 0123456789ab: email address".as_slice(),
        ),
        (Some(2), b"".as_slice(), b"secret diagnostic\n".as_slice()),
        (Some(137), b"".as_slice(), b"".as_slice()),
        (None, b"".as_slice(), b"".as_slice()),
    ] {
        assert!(
            matches!(
                delivery_privacy::classify_scan_output(code, stdout, stderr, base, head),
                delivery_privacy::ScanOutcome::Incomplete(_)
            ),
            "expected Incomplete for code={code:?} stdout={stdout:?} stderr={stderr:?}"
        );
    }
    match delivery_privacy::classify_scan_output(
        Some(1),
        b"",
        b"privacy-scan: 0123456789ab:fedcba987654: private path or secret\nprivacy-scan: 0123456789ab: email address\n",
        base,
        head,
    ) {
        delivery_privacy::ScanOutcome::Findings {
            finding_count,
            finding_rules,
        } => {
            assert_eq!(finding_count, 2);
            assert_eq!(finding_rules, vec!["email address", "private path or secret"]);
        }
        _ => panic!("expected Findings"),
    }
    assert!(matches!(
        delivery_privacy::classify_scan_output(
            Some(2),
            b"",
            b"privacy-scan: incomplete: full Git history required\n",
            base,
            head
        ),
        delivery_privacy::ScanOutcome::Incomplete("shallow_repository")
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn delivery_privacy_enforces_missing_runtime_timeout_cleanup_overflow_and_cancel() {
    let (dir, hub, _rx) = test_hub().await;
    let lead_branch = "lead/privacy-limits";
    let (_repo, base_sha, head_sha, _mirror) = setup_privacy_ticket_fixture(
        dir.path(),
        &hub,
        lead_branch,
        &[("src/ok.rs", "pub fn ok() {}\n")],
        "worker@users.noreply.github.com",
    );

    // 1. Missing python binary fails closed as runtime_unavailable.
    let missing = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            2,
            delivery_privacy::ScanRuntime {
                python_program: Some(FsPath::new("/nonexistent/polyclave-python3")),
                ..delivery_privacy::ScanRuntime::default()
            },
            || {},
        )
        .unwrap();
    assert_eq!(missing.status, DeliveryPrivacyStatus::Incomplete);
    assert!(!missing.passed);
    assert!(!missing.publish_authorized);
    assert_eq!(missing.reason, Some("runtime_unavailable"));

    // 2. Output overflow kills scanner and never leaks raw bytes.
    let overflow_script =
        b"import sys\nsys.stdout.write('SECRET_FLOOD_' * 512)\nsys.stdout.flush()\n";
    let overflow = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            2,
            delivery_privacy::ScanRuntime {
                timeout: Duration::from_secs(5),
                max_output_bytes: 1024,
                scanner_bytes: overflow_script,
                python_program: None,
                git_program: None,
            },
            || {},
        )
        .unwrap();
    assert_eq!(overflow.status, DeliveryPrivacyStatus::Incomplete);
    assert!(!overflow.passed);
    assert!(!overflow.publish_authorized);
    assert_eq!(overflow.reason, Some("output_limit_exceeded"));
    assert_ne!(overflow.scanner_version, bundled_scanner_version());
    assert!(!serde_json::to_string(&overflow)
        .unwrap()
        .contains("SECRET_FLOOD_"));
    assert_no_privacy_scratch_left(&hub.state);

    // 3. Scanner error printing synthetic secret returns incomplete without leaking stderr.
    let err_script = b"import sys\nsys.stderr.write('RAW_SCANNER_SECRET_TOKEN\\n')\nsys.exit(2)\n";
    let errored = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            2,
            delivery_privacy::ScanRuntime {
                timeout: Duration::from_secs(5),
                scanner_bytes: err_script,
                ..delivery_privacy::ScanRuntime::default()
            },
            || {},
        )
        .unwrap();
    assert_eq!(errored.status, DeliveryPrivacyStatus::Incomplete);
    assert!(!errored.passed);
    assert!(!errored.publish_authorized);
    assert_eq!(errored.reason, Some("incomplete_scan"));
    assert!(!serde_json::to_string(&errored)
        .unwrap()
        .contains("RAW_SCANNER_SECRET_TOKEN"));

    // 4. Timeout terminates both scanner and spawned grandchild process.
    let pid_file = dir.path().join("timeout-pids.txt");
    let pid_tmp = dir.path().join("timeout-pids.tmp");
    let timeout_script = format!(
        "import os, pathlib, subprocess, sys, time\n\
         child = subprocess.Popen([sys.executable, '-I', '-S', '-B', '-c', 'import time; time.sleep(60)'])\n\
         pathlib.Path({:?}).write_text(f'{{os.getpid()}} {{child.pid}}')\n\
         pathlib.Path({:?}).rename({:?})\n\
         child.wait()\n",
        pid_tmp.to_string_lossy(),
        pid_tmp.to_string_lossy(),
        pid_file.to_string_lossy()
    );
    let timed_out = hub
        .check_delivery_privacy_with_runtime(
            "t-priv",
            lead_branch,
            &head_sha,
            &base_sha,
            2,
            delivery_privacy::ScanRuntime {
                timeout: Duration::from_millis(1200),
                scanner_bytes: timeout_script.as_bytes(),
                ..delivery_privacy::ScanRuntime::default()
            },
            || {},
        )
        .unwrap();
    assert_eq!(timed_out.status, DeliveryPrivacyStatus::Incomplete);
    assert!(!timed_out.passed);
    assert!(!timed_out.publish_authorized);
    assert_eq!(timed_out.reason, Some("scanner_timeout"));
    if let Ok(pids_text) = std::fs::read_to_string(&pid_file) {
        for raw_pid in pids_text.split_whitespace() {
            let pid: u32 = raw_pid.parse().unwrap();
            assert_eq!(
                polyclave_os::process_identity(pid).unwrap(),
                None,
                "timed out scanner process {pid} must be terminated"
            );
        }
    } else {
        panic!("timeout scanner did not write pid file before deadline");
    }
    assert_no_privacy_scratch_left(&hub.state);

    // 5. Cancellation flag kills running scanner promptly without leaving scratch dirs.
    let cancel_ready = dir.path().join("cancel-ready.txt");
    let cancel_pid = dir.path().join("cancel-pid.txt");
    let cancel_script = format!(
        "import os, pathlib, time\n\
         pathlib.Path({:?}).write_text(str(os.getpid()))\n\
         pathlib.Path({:?}).write_text('ready')\n\
         time.sleep(60)\n",
        cancel_pid.to_string_lossy(),
        cancel_ready.to_string_lossy()
    );
    let hub_for_scan = hub.clone();
    let lead_owned = lead_branch.to_owned();
    let head_owned = head_sha.clone();
    let base_owned = base_sha.clone();
    let handle = std::thread::spawn(move || {
        hub_for_scan.check_delivery_privacy_with_runtime(
            "t-priv",
            &lead_owned,
            &head_owned,
            &base_owned,
            2,
            delivery_privacy::ScanRuntime {
                timeout: Duration::from_secs(10),
                scanner_bytes: cancel_script.as_bytes(),
                ..delivery_privacy::ScanRuntime::default()
            },
            || {},
        )
    });
    let wait_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !cancel_ready.exists() {
        assert!(
            std::time::Instant::now() < wait_deadline,
            "cancel test script never became ready"
        );
        std::thread::park_timeout(Duration::from_millis(5));
    }
    hub.lifecycle.shutdown.cancel();
    let cancelled = handle.join().unwrap().unwrap();
    assert_eq!(cancelled.status, DeliveryPrivacyStatus::Incomplete);
    assert!(!cancelled.passed);
    assert!(!cancelled.publish_authorized);
    assert_eq!(cancelled.reason, Some("scanner_cancelled"));
    let pid: u32 = std::fs::read_to_string(&cancel_pid)
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        polyclave_os::process_identity(pid).unwrap(),
        None,
        "cancelled scanner process {pid} must be terminated"
    );
    assert_no_privacy_scratch_left(&hub.state);

    hub.close().await;
}

mod delivery_push_tests {
    use super::*;
    use polyclave_hub::pr_gate::candidate_push::{
        BeforeSendCheck, CandidatePushError, CandidatePushErrorKind, CandidatePushOutcome,
        CandidatePushRequest, CandidatePushStatus, CandidatePusher, CandidateRemoteTips,
    };
    use polyclave_hub::publish_origin::PublishTarget;
    use polyclave_store::OriginSnapshot;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::sync::Notify;

    struct PreflightBarrier {
        entered: Arc<Notify>,
        release: Arc<Notify>,
        armed: AtomicBool,
    }

    impl PreflightBarrier {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                entered: Arc::new(Notify::new()),
                release: Arc::new(Notify::new()),
                armed: AtomicBool::new(true),
            })
        }
    }

    #[derive(Default)]
    struct IsolatedBareRemotePusher {
        remotes: Mutex<HashMap<String, PathBuf>>,
        barriers: Mutex<HashMap<String, Arc<PreflightBarrier>>>,
        ls_remote_calls: AtomicUsize,
        push_calls: AtomicUsize,
        before_send_calls: AtomicUsize,
        active_calls: AtomicUsize,
        max_active_calls: AtomicUsize,
        lost_ack: AtomicBool,
        forced_error: Mutex<Option<CandidatePushError>>,
        forced_outcome: Mutex<Option<CandidatePushOutcome>>,
    }

    impl IsolatedBareRemotePusher {
        fn register_remote(&self, slug: &str, bare_path: PathBuf) {
            self.remotes
                .lock()
                .unwrap()
                .insert(slug.to_ascii_lowercase(), bare_path);
        }

        fn set_barrier(&self, slug: &str, barrier: Arc<PreflightBarrier>) {
            self.barriers
                .lock()
                .unwrap()
                .insert(slug.to_ascii_lowercase(), barrier);
        }

        fn remote_path(&self, target: &PublishTarget) -> PathBuf {
            self.remotes
                .lock()
                .unwrap()
                .get(&target.repo_slug().to_ascii_lowercase())
                .cloned()
                .expect("test bare remote registered")
        }

        fn bump_active(&self) -> ActiveCallGuard<'_> {
            let cur = self.active_calls.fetch_add(1, Ordering::SeqCst) + 1;
            let mut max = self.max_active_calls.load(Ordering::SeqCst);
            while cur > max {
                match self.max_active_calls.compare_exchange_weak(
                    max,
                    cur,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break,
                    Err(seen) => max = seen,
                }
            }
            ActiveCallGuard(&self.active_calls)
        }

        fn read_tips_sync(
            &self,
            remote: &FsPath,
            dest_ref: &str,
        ) -> Result<CandidateRemoteTips, CandidatePushError> {
            self.ls_remote_calls.fetch_add(1, Ordering::SeqCst);
            let out = run_read_only_git(
                remote,
                &[
                    "ls-remote",
                    "--refs",
                    "--",
                    remote.to_str().unwrap(),
                    "refs/heads/main",
                    dest_ref,
                ],
            )
            .map_err(|_| CandidatePushError {
                kind: CandidatePushErrorKind::TransportUnavailable,
                reason: "could not read remote refs",
                push_attempted: false,
                observed_tips: None,
            })?;
            if !out.status.success() {
                return Err(CandidatePushError {
                    kind: CandidatePushErrorKind::TransportUnavailable,
                    reason: "could not read remote refs",
                    push_attempted: false,
                    observed_tips: None,
                });
            }
            let text = String::from_utf8_lossy(&out.stdout);
            let mut main_sha = None;
            let mut candidate_sha = None;
            for line in text.lines() {
                if let Some((oid, name)) = line.split_once('\t') {
                    if name == "refs/heads/main" {
                        main_sha = Some(oid.to_owned());
                    } else if name == dest_ref {
                        candidate_sha = Some(oid.to_owned());
                    }
                }
            }
            Ok(CandidateRemoteTips {
                main_sha,
                candidate_sha,
            })
        }
    }

    struct ActiveCallGuard<'a>(&'a AtomicUsize);
    impl Drop for ActiveCallGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl CandidatePusher for IsolatedBareRemotePusher {
        fn read_remote_tips<'a>(
            &'a self,
            target: &'a PublishTarget,
            _repo_path: &'a FsPath,
            lead_branch: &'a str,
        ) -> BoxFuture<'a, Result<CandidateRemoteTips, CandidatePushError>> {
            let remote = self.remote_path(target);
            let dest_ref = format!("refs/heads/{lead_branch}");
            Box::pin(async move { self.read_tips_sync(&remote, &dest_ref) })
        }

        fn push_candidate<'a>(
            &'a self,
            req: CandidatePushRequest,
        ) -> BoxFuture<'a, Result<CandidatePushOutcome, CandidatePushError>> {
            self.push_candidate_guarded(req, Arc::new(|| Ok(())))
        }

        fn push_candidate_guarded<'a>(
            &'a self,
            req: CandidatePushRequest,
            before_send: BeforeSendCheck,
        ) -> BoxFuture<'a, Result<CandidatePushOutcome, CandidatePushError>> {
            Box::pin(async move {
                let _active = self.bump_active();
                if let Some(err) = self.forced_error.lock().unwrap().take() {
                    return Err(err);
                }
                if let Some(outcome) = self.forced_outcome.lock().unwrap().take() {
                    return Ok(outcome);
                }

                let remote = self.remote_path(&req.target);
                let dest_ref = format!("refs/heads/{}", req.lead_branch);
                let preflight = self.read_tips_sync(&remote, &dest_ref)?;
                match preflight.main_sha.as_deref() {
                    None => {
                        return Err(CandidatePushError {
                            kind: CandidatePushErrorKind::BaselineMissing,
                            reason: "remote main branch does not exist",
                            push_attempted: false,
                            observed_tips: Some(preflight),
                        });
                    }
                    Some(m) if m != req.expected_base_sha => {
                        return Err(CandidatePushError {
                            kind: CandidatePushErrorKind::BaselineMismatch,
                            reason: "remote main branch does not match expected baseline",
                            push_attempted: false,
                            observed_tips: Some(preflight),
                        });
                    }
                    Some(_) => {}
                }
                if let Some(existing) = preflight.candidate_sha.as_deref() {
                    if existing != req.expected_sha {
                        return Err(CandidatePushError {
                            kind: CandidatePushErrorKind::CandidateConflict,
                            reason: "remote candidate branch already exists at a different commit",
                            push_attempted: false,
                            observed_tips: Some(preflight),
                        });
                    }
                }

                // Deterministic slow-preflight pause point (after ls-remote, before
                // AlreadyPublished return or git push).
                let barrier = self
                    .barriers
                    .lock()
                    .unwrap()
                    .get(&req.target.repo_slug().to_ascii_lowercase())
                    .cloned();
                if let Some(barrier) = barrier {
                    if barrier.armed.swap(false, Ordering::SeqCst) {
                        let wait_release = barrier.release.notified();
                        barrier.entered.notify_waiters();
                        wait_release.await;
                    }
                }

                self.before_send_calls.fetch_add(1, Ordering::SeqCst);
                before_send().map_err(|mut err| {
                    err.push_attempted = false;
                    err
                })?;

                if preflight.candidate_sha.as_deref() == Some(req.expected_sha.as_str()) {
                    return Ok(CandidatePushOutcome {
                        status: CandidatePushStatus::AlreadyPublished,
                        repo_slug: req.target.repo_slug().to_owned(),
                        lead_branch: req.lead_branch,
                        candidate_ref: dest_ref,
                        remote_main_sha: req.expected_base_sha,
                        remote_candidate_sha: req.expected_sha,
                        push_attempted: false,
                    });
                }

                self.push_calls.fetch_add(1, Ordering::SeqCst);
                let refspec = format!("{}:{dest_ref}", req.expected_sha);
                let out = run_clean_git(
                    &req.repo_path,
                    &[
                        "push",
                        "--porcelain",
                        "--no-follow-tags",
                        "--recurse-submodules=no",
                        "--",
                        remote.to_str().unwrap(),
                        &refspec,
                    ],
                )
                .map_err(|_| CandidatePushError {
                    kind: CandidatePushErrorKind::AmbiguousTransport,
                    reason: "push command failed",
                    push_attempted: true,
                    observed_tips: None,
                })?;
                let lost_ack = self.lost_ack.swap(false, Ordering::SeqCst);
                let observed = self.read_tips_sync(&remote, &dest_ref)?;
                if observed.main_sha.as_deref() == Some(req.expected_base_sha.as_str())
                    && observed.candidate_sha.as_deref() == Some(req.expected_sha.as_str())
                {
                    let status = if out.status.success() && !lost_ack {
                        CandidatePushStatus::Pushed
                    } else {
                        CandidatePushStatus::Reconciled
                    };
                    return Ok(CandidatePushOutcome {
                        status,
                        repo_slug: req.target.repo_slug().to_owned(),
                        lead_branch: req.lead_branch,
                        candidate_ref: dest_ref,
                        remote_main_sha: req.expected_base_sha,
                        remote_candidate_sha: req.expected_sha,
                        push_attempted: true,
                    });
                }
                Err(CandidatePushError {
                    kind: CandidatePushErrorKind::PostPushMismatch,
                    reason: "remote read-back did not confirm pushed candidate",
                    push_attempted: true,
                    observed_tips: Some(observed),
                })
            })
        }
    }

    struct PushFixture {
        repo: PathBuf,
        bare_remote: PathBuf,
        mirror: PathBuf,
        base_sha: String,
        c1_sha: String,
        pusher: Arc<IsolatedBareRemotePusher>,
    }

    fn init_bare_remote(base_dir: &FsPath, name: &str, repo: &FsPath, base_sha: &str) -> PathBuf {
        let bare = base_dir.join(name);
        std::fs::create_dir_all(&bare).unwrap();
        git_cmd(&bare, &["init", "--bare", "--initial-branch=main"]);
        git_cmd(
            repo,
            &[
                "push",
                bare.to_str().unwrap(),
                &format!("{base_sha}:refs/heads/main"),
            ],
        );
        bare
    }

    struct PushFixtureSpec<'a> {
        prefix: &'a str,
        ticket_id: &'a str,
        hub_session_id: &'a str,
        lead_branch: &'a str,
        slug: &'a str,
        origin_url: Option<&'a str>,
        files: &'a [(&'a str, &'a str)],
    }

    fn setup_named_push_fixture(
        root: &FsPath,
        hub: &Hub,
        spec: PushFixtureSpec<'_>,
        pusher: Arc<IsolatedBareRemotePusher>,
    ) -> PushFixture {
        let PushFixtureSpec {
            prefix,
            ticket_id,
            hub_session_id,
            lead_branch,
            slug,
            origin_url,
            files,
        } = spec;
        let repo = root.join(format!("{prefix}-repo"));
        std::fs::create_dir_all(&repo).unwrap();
        git_cmd(&repo, &["init", "-b", "main"]);
        git_cmd(&repo, &["config", "core.autocrlf", "false"]);
        git_cmd(&repo, &["config", "core.eol", "lf"]);
        git_cmd(&repo, &["config", "user.name", "Owner"]);
        git_cmd(
            &repo,
            &["config", "user.email", "owner@users.noreply.github.com"],
        );
        std::fs::write(repo.join("README.md"), "base\n").unwrap();
        git_cmd(&repo, &["add", "README.md"]);
        git_cmd(&repo, &["commit", "-m", "base"]);
        let base_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

        let mirrors_dir = root.join(format!("{prefix}-mirrors"));
        std::fs::create_dir_all(&mirrors_dir).unwrap();
        let mirrors = MirrorManager::new(&mirrors_dir).unwrap();
        let run_id = match prefix {
            "dp" => "rb2000001",
            "no" => "rb2000002",
            "dpa" => "rb2000003",
            "dpb" => "rb2000004",
            _ => "rb2000005",
        }
        .to_owned();
        let run_git = mirrors.admit(&repo, &run_id, "main").unwrap();
        let work = root.join(format!("{prefix}-work"));
        git_cmd(
            root,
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
        git_cmd(
            &work,
            &["config", "user.email", "worker@users.noreply.github.com"],
        );
        for (rel, body) in files {
            let target = work.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&target, body).unwrap();
        }
        git_cmd(&work, &["add", "-A"]);
        git_cmd(
            &work,
            &[
                "commit",
                "-m",
                "candidate change",
                "--trailer",
                &format!("Run-Id: {run_id}"),
            ],
        );
        let c1_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
        git_cmd(
            &work,
            &[
                "push",
                run_git.mirror.to_str().unwrap(),
                &format!("HEAD:refs/heads/agent/{run_id}/a1"),
            ],
        );
        git_cmd(&repo, &["branch", lead_branch, &base_sha]);
        git_cmd(
            &repo,
            &[
                "fetch",
                run_git.mirror.to_str().unwrap(),
                &format!("refs/heads/agent/{run_id}/a1:refs/heads/{lead_branch}"),
            ],
        );

        let bare_remote = init_bare_remote(root, &format!("{prefix}-remote.git"), &repo, &base_sha);
        pusher.register_remote(slug, bare_remote.clone());
        hub.set_candidate_pusher(pusher.clone());

        let repo_canon = polyclave_os::canonical_real_path(&repo).unwrap();
        let repo_str = repo_canon.to_str().unwrap().to_owned();
        let mirror_str = run_git.mirror.to_str().unwrap().to_owned();
        let base_db = base_sha.clone();
        let c1_db = c1_sha.clone();
        let lead_db = lead_branch.to_owned();
        let ticket_db = ticket_id.to_owned();
        let hub_db = hub_session_id.to_owned();
        let worker_db = format!("w-{prefix}");
        let req_db = format!("req-{prefix}");
        let run_db = run_id.clone();
        hub.store
            .write(move |db| {
                db.execute(
                    "INSERT OR REPLACE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,'Hub','hub',?2,'api','m1','now')",
                    params![hub_db, repo_str],
                )?;
                db.execute(
                    "INSERT OR REPLACE INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,'PushWorker','worker','codex',?2,'api','gpt-5','now')",
                    params![worker_db, repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES(?1,?2,?3,'Candidate Push','{\"goal\":\"push\",\"allowed_paths\":[\"**\"]}','explicit_user',4,1,'active','now','now')",
                    params![ticket_db, hub_db, repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?5,?6,'codex','gpt-5','push task',?7,'main',?8,?9,?9,'done',NULL,'agent','now','now')",
                    params![run_db, ticket_db, hub_db, worker_db, req_db, repo_str, mirror_str, base_db, c1_db],
                )?;
                db.execute(
                    "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                     VALUES(?1,1,?2,?3,'completed','now','now')",
                    params![run_db, format!("agent/{run_db}/a1"), repo_str],
                )?;
                let attempt_id = db.last_insert_rowid();
                db.execute(
                    "UPDATE runs SET accepted_attempt_id=?1 WHERE id=?2",
                    params![attempt_id, run_db],
                )?;
                db.execute(
                    "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                     VALUES(?1,?2,?3,'start','completed','authorized','host','boot',?4,'now','now')",
                    params![worker_db, run_db, attempt_id, format!("tok-{run_db}")],
                )?;
                let turn_id = db.last_insert_rowid();
                db.execute(
                    "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                     VALUES(?1,?2,?3,1,?4,'now')",
                    params![
                        run_db,
                        attempt_id,
                        turn_id,
                        format!("{{\"sha\":\"{c1_db}\",\"tests\":null,\"branch\":\"{lead_db}\"}}")
                    ],
                )?;
                Ok(())
            })
            .unwrap();
        if let Some(url) = origin_url {
            hub.store
                .record_run_origin_snapshot(
                    &run_id,
                    OriginSnapshot {
                        urls: vec![url.to_owned()],
                        push_urls: Vec::new(),
                    },
                )
                .unwrap();
        }
        hub.store
            .set_project_control_state(
                repo_canon.to_str().unwrap(),
                polyclave_store::ControlMode::ExternalHub,
                Some(1),
                Some("external-lead"),
            )
            .unwrap();

        PushFixture {
            repo: repo_canon,
            bare_remote,
            mirror: run_git.mirror,
            base_sha,
            c1_sha,
            pusher,
        }
    }

    fn setup_push_fixture(
        root: &FsPath,
        hub: &Hub,
        lead_branch: &str,
        files: &[(&str, &str)],
    ) -> PushFixture {
        setup_named_push_fixture(
            root,
            hub,
            PushFixtureSpec {
                prefix: "dp",
                ticket_id: "t-push",
                hub_session_id: "hub",
                lead_branch,
                slug: "org/repo",
                origin_url: Some("https://github.com/org/repo.git"),
                files,
            },
            Arc::new(IsolatedBareRemotePusher::default()),
        )
    }

    fn push_payload(lead_branch: &str, head_sha: &str, base_sha: &str, epoch: i64) -> Value {
        json!({
            "lead_branch": lead_branch,
            "expected_sha": head_sha,
            "expected_base_sha": base_sha,
            "expected_epoch": epoch,
        })
    }

    fn production_router(hub: &Hub) -> Router {
        crate::routes::router(
            crate::routes::App {
                store: hub.store.clone(),
                runs: hub.runs.clone(),
                runner: hub.runner.clone(),
                stream: hub.stream.clone(),
                hub: Some(hub.clone()),
            },
            crate::auth::LocalAuth::with_store("owner".into(), 4310, Some(hub.store.clone())),
        )
    }

    fn post_with_token(path: &str, token: &str, body: Value) -> Request<Body> {
        Request::post(path)
            .header("host", "127.0.0.1:4310")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    fn remote_tip(bare: &FsPath, full_ref: &str) -> Option<String> {
        let out = run_read_only_git(bare, &["show-ref", "--verify", full_ref]).unwrap();
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .map(str::to_owned)
    }

    async fn read_json(res: axum::response::Response) -> (StatusCode, String, Value) {
        let status = res.status();
        let raw = res.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let val = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("expected JSON response (status {status}): {e}: {text}"));
        (status, text, val)
    }

    #[tokio::test]
    async fn delivery_push_publishes_exact_candidate_confirms_remote_and_handles_repeat_and_reconcile(
    ) {
        let (dir, hub, _rx) = test_hub().await;
        let lead_branch = "lead/push-ok";
        let fix = setup_push_fixture(
            dir.path(),
            &hub,
            lead_branch,
            &[("src/ok.rs", "pub fn ok() -> i32 { 7 }\n")],
        );
        // Register matching project policy with DesignatedMerger (canonical casing).
        hub.store
            .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
                repo_slug: "Org/Repo".into(),
                protected_mode: Some(polyclave_proto::ProtectedMode::DesignatedMerger),
                merger_login: Some("reviewer".into()),
                updated_at: String::new(),
                merge_mode: None,
                extra_sensitive_paths: Vec::new(),
            })
            .unwrap();
        // Poison live .git/config origin with a secret and unrelated host; never consulted or leaked.
        let origin_secret = "fixture-only-live-origin-secret-777";
        git_cmd(
            &fix.repo,
            &[
                "remote",
                "add",
                "origin",
                &format!("https://user:{origin_secret}@example.invalid/evil/other.git"),
            ],
        );

        let repo_refs_before = git_cmd(&fix.repo, &["for-each-ref"]);
        let mirror_refs_before = git_cmd(&fix.mirror, &["for-each-ref"]);
        let app = production_router(&hub);
        let path = "/api/tickets/t-push/delivery-push";
        let payload = push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2);

        // 1. First push creates exact remote candidate ref and never approves merge.
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(path, "owner", payload.clone()))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={text}");
        assert!(!text.contains(origin_secret));
        assert!(!text.contains(fix.repo.to_str().unwrap()));
        assert!(!text.contains(fix.bare_remote.to_str().unwrap()));
        assert!(!text.contains(hub.state.to_str().unwrap()));
        assert_eq!(body["status"], "pushed");
        assert_eq!(body["pushed"], true);
        assert_eq!(body["push_attempted"], true);
        assert_eq!(body["remote_confirmed"], true);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        assert_eq!(body["repo_slug"], "Org/Repo");
        assert_eq!(body["source_branch"], lead_branch);
        assert_eq!(body["source_sha"], fix.c1_sha);
        assert_eq!(body["target_sha"], fix.base_sha);
        assert_eq!(body["control_mode"], "external_hub");
        assert_eq!(body["control_epoch"], 2);
        assert_eq!(body["privacy"]["status"], "clean");
        assert_eq!(body["privacy"]["passed"], true);
        assert_eq!(
            body["privacy"]["scanner_version"],
            bundled_scanner_version()
        );
        assert_eq!(body["remote"]["repo_slug"], "Org/Repo");
        assert_eq!(
            body["remote"]["candidate_ref"],
            format!("refs/heads/{lead_branch}")
        );
        assert_eq!(body["remote"]["main_sha"], fix.base_sha);
        assert_eq!(body["remote"]["candidate_sha"], fix.c1_sha);
        assert_eq!(
            remote_tip(&fix.bare_remote, "refs/heads/main"),
            Some(fix.base_sha.clone())
        );
        assert_eq!(
            remote_tip(&fix.bare_remote, &format!("refs/heads/{lead_branch}")),
            Some(fix.c1_sha.clone())
        );
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fix.pusher.before_send_calls.load(Ordering::SeqCst), 1);
        assert_no_privacy_scratch_left(&hub.state);

        // 2. Repeat returns already_published without spawning another push.
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(path, "owner", payload))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={text}");
        assert_eq!(body["status"], "already_published");
        assert_eq!(body["pushed"], false);
        assert_eq!(body["push_attempted"], false);
        assert_eq!(body["remote_confirmed"], true);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 1);

        // 3. Conflicting existing candidate ref (even fast-forwardable!) refuses without pushing.
        let conflict_branch = "lead/push-conflict";
        git_cmd(&fix.repo, &["branch", conflict_branch, &fix.c1_sha]);
        git_cmd(
            &fix.bare_remote,
            &["branch", conflict_branch, &fix.base_sha],
        );
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(
                    path,
                    "owner",
                    push_payload(conflict_branch, &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["code"], "candidate_conflict");
        assert_eq!(body["push_attempted"], false);
        assert_eq!(body["remote_confirmed"], false);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        assert_eq!(
            remote_tip(&fix.bare_remote, &format!("refs/heads/{conflict_branch}")),
            Some(fix.base_sha.clone())
        );
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 1);

        // 4. Lost acknowledgement after real push reconciles cleanly via read-back.
        let recon_branch = "lead/push-recon";
        git_cmd(&fix.repo, &["branch", recon_branch, &fix.c1_sha]);
        fix.pusher.lost_ack.store(true, Ordering::SeqCst);
        let (status, text, body) = read_json(
            app.oneshot(post_with_token(
                path,
                "owner",
                push_payload(recon_branch, &fix.c1_sha, &fix.base_sha, 2),
            ))
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={text}");
        assert_eq!(body["status"], "reconciled");
        assert_eq!(body["pushed"], false);
        assert_eq!(body["push_attempted"], true);
        assert_eq!(body["remote_confirmed"], true);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        assert_eq!(
            remote_tip(&fix.bare_remote, &format!("refs/heads/{recon_branch}")),
            Some(fix.c1_sha.clone())
        );
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 2);

        // Local repo/mirror refs (except the extra test branches added explicitly) and pr_gates untouched.
        assert_eq!(
            git_cmd(&fix.repo, &["rev-parse", "refs/heads/main"]),
            fix.base_sha
        );
        assert_eq!(
            git_cmd(
                &fix.repo,
                &["rev-parse", &format!("refs/heads/{lead_branch}")]
            ),
            fix.c1_sha
        );
        assert_eq!(git_cmd(&fix.mirror, &["for-each-ref"]), mirror_refs_before);
        assert!(repo_refs_before.contains("refs/heads/lead/push-ok"));
        assert!(hub.store.list_pr_gates().unwrap().is_empty());
        hub.close().await;
    }

    #[tokio::test]
    async fn delivery_push_enforces_owner_auth_and_strict_json_without_side_effects() {
        let (dir, hub, _rx) = test_hub().await;
        let lead_branch = "lead/push-auth";
        let fix = setup_push_fixture(
            dir.path(),
            &hub,
            lead_branch,
            &[("src/ok.rs", "pub fn ok() {}\n")],
        );
        let (_, local_cli_token) = hub.store.issue_local_cli_device_token("lead").unwrap();
        let (_, owner_dev_secret) = hub
            .store
            .create_device_invite(
                polyclave_proto::ClientKind::Cli,
                "owner-cli".into(),
                60,
                polyclave_store::stage3::DeviceAccess::Owner,
            )
            .unwrap();
        let (_, owner_dev_token) = hub
            .store
            .exchange_pairing_ticket(&owner_dev_secret, None)
            .unwrap();
        let (_, pair_secret) = hub
            .store
            .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "remote-cli", 60)
            .unwrap();
        let (_, remote_legacy_token) = hub
            .store
            .exchange_pairing_ticket(&pair_secret, Some("peer".into()))
            .unwrap();
        let (_, reader_secret) = hub
            .store
            .create_device_invite(
                polyclave_proto::ClientKind::Cli,
                "reader".into(),
                60,
                polyclave_store::stage3::DeviceAccess::ReadOnly {
                    project_ids: vec!["hub".into()],
                },
            )
            .unwrap();
        let (_, reader_token) = hub
            .store
            .exchange_pairing_ticket(&reader_secret, Some("reader-peer".into()))
            .unwrap();

        let app = production_router(&hub);
        let path = "/api/tickets/t-push/delivery-push";
        let valid_body = push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2);

        let unauth = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header("host", "127.0.0.1:4310")
                    .header("content-type", "application/json")
                    .body(Body::from(valid_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        for (login, token) in [
            ("peer", remote_legacy_token.as_str()),
            ("reader-peer", reader_token.as_str()),
        ] {
            let res = app
                .clone()
                .oneshot(
                    Request::post(path)
                        .header("host", "remote.example")
                        .header("Tailscale-User-Login", login)
                        .header("authorization", format!("Bearer {token}"))
                        .header("content-type", "application/json")
                        .body(Body::from(valid_body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
        }
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 0);

        let bad_payloads = [
            json!({}),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": lead_branch, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "repo_cwd": fix.repo.to_str().unwrap() }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "remote_url": "https://example.invalid/r.git" }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "url": "https://example.invalid/r.git" }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "credentials": "tok" }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "flags": ["--force"] }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "authorized": true }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "approved": true }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "skip_scan": true }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "scanner_path": "scripts/privacy_scan.py" }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 0 }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": -1 }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2.5 }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": "2" }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": null }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": true }),
            json!({ "lead_branch": "main", "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": "refs/heads/lead/push-auth", "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": "lead/a..b", "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": "lead/a:b", "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": "lead/", "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": lead_branch, "expected_sha": &fix.c1_sha[..12], "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.c1_sha.to_ascii_uppercase(), "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
            json!({ "lead_branch": lead_branch, "expected_sha": fix.base_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
        ];
        for payload in bad_payloads {
            let (status, text, _) = read_json(
                app.clone()
                    .oneshot(post_with_token(path, "owner", payload.clone()))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "expected 400 for {payload}: {text}"
            );
        }
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            remote_tip(&fix.bare_remote, &format!("refs/heads/{lead_branch}")),
            None
        );

        // LocalCli, paired Owner device, and owner bearer token are authorized.
        for (idx, token) in [local_cli_token.as_str(), owner_dev_token.as_str(), "owner"]
            .into_iter()
            .enumerate()
        {
            let (status, text, body) = read_json(
                app.clone()
                    .oneshot(post_with_token(path, token, valid_body.clone()))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "token idx {idx}: {text}");
            let expected_status = if idx == 0 {
                "pushed"
            } else {
                "already_published"
            };
            assert_eq!(body["status"], expected_status);
        }
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 1);
        assert_no_privacy_scratch_left(&hub.state);
        hub.close().await;
    }

    #[tokio::test]
    async fn delivery_push_denies_origin_policy_mismatch_wrong_ticket_and_scan_failure() {
        // 1. Missing origin snapshot refuses even when live .git/config has valid GitHub origin.
        let (dir, hub, _rx) = test_hub().await;
        let lead_branch = "lead/push-no-origin";
        let fix = setup_named_push_fixture(
            dir.path(),
            &hub,
            PushFixtureSpec {
                prefix: "no",
                ticket_id: "t-no",
                hub_session_id: "hub",
                lead_branch,
                slug: "org/repo",
                origin_url: None,
                files: &[("src/ok.rs", "pub fn ok() {}\n")],
            },
            Arc::new(IsolatedBareRemotePusher::default()),
        );
        git_cmd(
            &fix.repo,
            &["remote", "add", "origin", "https://github.com/org/repo.git"],
        );
        let app = production_router(&hub);
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(
                    "/api/tickets/t-no/delivery-push",
                    "owner",
                    push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["reason"], "origin_missing");
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 0);

        // Missing ticket -> 404.
        let (status, _, _) = read_json(
            app.clone()
                .oneshot(post_with_token(
                    "/api/tickets/t-missing/delivery-push",
                    "owner",
                    push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        hub.close().await;

        // 2. Ambiguous, untrusted, mismatched origins, mismatched pr_gate, LocalOnly, wrong ticket.
        for (label, snapshot, expected_reason) in [
            (
                "several-urls",
                OriginSnapshot {
                    urls: vec![
                        "https://github.com/org/repo.git".into(),
                        "https://github.com/org/other.git".into(),
                    ],
                    push_urls: Vec::new(),
                },
                "origin_ambiguous",
            ),
            (
                "separate-pushurl",
                OriginSnapshot {
                    urls: vec!["https://github.com/org/repo.git".into()],
                    push_urls: vec!["https://github.com/org/evil.git".into()],
                },
                "origin_ambiguous",
            ),
            (
                "non-github",
                OriginSnapshot {
                    urls: vec!["https://gitlab.example/org/repo.git".into()],
                    push_urls: Vec::new(),
                },
                "origin_untrusted",
            ),
        ] {
            let (d, h, _r) = test_hub().await;
            let fx = setup_push_fixture(
                d.path(),
                &h,
                "lead/push-bad-orig",
                &[("a.rs", "fn a(){}\n")],
            );
            h.store
                .write(|db| {
                    db.execute("DELETE FROM run_publish_origins", [])?;
                    Ok(())
                })
                .unwrap();
            h.store
                .record_run_origin_snapshot("rb2000001", snapshot)
                .unwrap();
            let a = production_router(&h);
            let (st, tx, bd) = read_json(
                a.oneshot(post_with_token(
                    "/api/tickets/t-push/delivery-push",
                    "owner",
                    push_payload("lead/push-bad-orig", &fx.c1_sha, &fx.base_sha, 2),
                ))
                .await
                .unwrap(),
            )
            .await;
            assert_eq!(st, StatusCode::CONFLICT, "{label}: {tx}");
            assert_eq!(bd["reason"], expected_reason, "{label}: {tx}");
            assert_eq!(fx.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
            assert_eq!(fx.pusher.push_calls.load(Ordering::SeqCst), 0);
            h.close().await;
        }

        // Second run on ticket with conflicting GitHub origin -> origin_mismatch.
        let (dir, hub, _rx) = test_hub().await;
        let fix = setup_push_fixture(dir.path(), &hub, "lead/push-mm", &[("a.rs", "fn a(){}\n")]);
        let repo_str = fix.repo.to_str().unwrap().to_owned();
        let mirror_str = fix.mirror.to_str().unwrap().to_owned();
        let base_db = fix.base_sha.clone();
        hub.store
            .write(move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-dp-2','PushWorker2','worker','codex',?1,'api','gpt-5','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('rb2000009','t-push','hub','w-dp-2','req-dp-2',?1,'codex','gpt-5','other',?2,'main',?3,'failed','now','now')",
                    params![repo_str, mirror_str, base_db],
                )?;
                Ok(())
            })
            .unwrap();
        hub.store
            .record_run_origin_snapshot(
                "rb2000009",
                OriginSnapshot {
                    urls: vec!["https://github.com/org/other.git".into()],
                    push_urls: Vec::new(),
                },
            )
            .unwrap();
        let app = production_router(&hub);
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(
                    "/api/tickets/t-push/delivery-push",
                    "owner",
                    push_payload("lead/push-mm", &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["reason"], "origin_mismatch");
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        hub.store
            .write(|db| {
                db.execute(
                    "DELETE FROM run_publish_origins WHERE run_id='rb2000009'",
                    [],
                )?;
                db.execute("DELETE FROM runs WHERE id='rb2000009'", [])?;
                Ok(())
            })
            .unwrap();

        // Wrong ticket (t-other owns no commits in lead/push-mm) -> foreign_commit.
        let repo_str = fix.repo.to_str().unwrap().to_owned();
        hub.store
            .write(move |db| {
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t-other','hub',?1,'Wrong Ticket','{\"goal\":\"x\",\"allowed_paths\":[\"**\"]}','explicit_user',4,0,'active','now','now')",
                    [&repo_str],
                )?;
                Ok(())
            })
            .unwrap();
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(
                    "/api/tickets/t-other/delivery-push",
                    "owner",
                    push_payload("lead/push-mm", &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["reason"], "foreign_commit");
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);

        // Mismatched pr_gate repo_slug -> destination_mismatch.
        let gate = hub
            .store
            .create_job_branch_pr_gate(
                polyclave_store::NewJobBranchPrGate {
                    run_id: "rb2000001".into(),
                    ticket_id: "t-push".into(),
                    repo_slug: "org/other".into(),
                    job_branch: "lead/push-mm".into(),
                    base_branch: "main".into(),
                    base_sha: fix.base_sha.clone(),
                    head_sha: fix.c1_sha.clone(),
                    touched_paths: vec!["a.rs".into()],
                },
                Some("daily_heterogeneous".into()),
                Some(polyclave_proto::ScmPolicy::SingleAccount),
                None,
            )
            .unwrap();
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(
                    "/api/tickets/t-push/delivery-push",
                    "owner",
                    push_payload("lead/push-mm", &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["reason"], "destination_mismatch");
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        let gate_id = gate.id.clone();
        hub.store
            .write(move |db| {
                db.execute("DELETE FROM pr_gates WHERE id=?1", [&gate_id])?;
                Ok(())
            })
            .unwrap();

        // LocalOnly global review policy -> local_only_policy.
        hub.store
            .set_review_policy(
                polyclave_proto::ReviewMode::Off,
                Vec::new(),
                2,
                polyclave_proto::ScmPolicy::LocalOnly,
            )
            .unwrap();
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(
                    "/api/tickets/t-push/delivery-push",
                    "owner",
                    push_payload("lead/push-mm", &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["reason"], "local_only_policy");
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        hub.store
            .set_review_policy(
                polyclave_proto::ReviewMode::Off,
                Vec::new(),
                2,
                polyclave_proto::ScmPolicy::SingleAccount,
            )
            .unwrap();

        // Incomplete privacy scan (missing python runtime) -> privacy_incomplete, zero remote calls.
        hub.set_delivery_push_test_hooks(Some(delivery_push::TestHooks {
            python_program: Some(dir.path().join("no-such-python3")),
            after_scan: None,
        }));
        let (status, text, body) = read_json(
            app.oneshot(post_with_token(
                "/api/tickets/t-push/delivery-push",
                "owner",
                push_payload("lead/push-mm", &fix.c1_sha, &fix.base_sha, 2),
            ))
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["code"], "privacy_incomplete");
        assert_eq!(body["privacy"]["status"], "incomplete");
        assert_eq!(body["push_attempted"], false);
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 0);
        hub.close().await;

        // 3. Privacy findings refuse push without leaking matched bytes, paths, or OIDs.
        let (dir, hub, _rx) = test_hub().await;
        let leak_path = ["/", "Users", "/fixture/private-push-secret.txt"].concat();
        let leak_email = ["push-leak", "@", "private.invalid"].concat();
        let leak_body = format!("{leak_path}\n{leak_email}\n");
        let fix = setup_push_fixture(
            dir.path(),
            &hub,
            "lead/push-dirty",
            &[("src/leak-file.txt", &leak_body)],
        );
        let app = production_router(&hub);
        let (status, text, body) = read_json(
            app.oneshot(post_with_token(
                "/api/tickets/t-push/delivery-push",
                "owner",
                push_payload("lead/push-dirty", &fix.c1_sha, &fix.base_sha, 2),
            ))
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={text}");
        assert_eq!(body["code"], "privacy_findings");
        assert_eq!(body["privacy"]["status"], "findings");
        assert_eq!(body["privacy"]["finding_count"], 2);
        assert_eq!(body["push_attempted"], false);
        assert_eq!(body["remote_confirmed"], false);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        for forbidden in [
            leak_path.as_str(),
            leak_email.as_str(),
            "leak-file.txt",
            fix.repo.to_str().unwrap(),
        ] {
            assert!(!text.contains(forbidden), "leaked {forbidden:?} in {text}");
        }
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            remote_tip(&fix.bare_remote, "refs/heads/lead/push-dirty"),
            None
        );
        assert_no_privacy_scratch_left(&hub.state);
        hub.close().await;
    }

    #[tokio::test]
    async fn delivery_push_rechecks_stale_state_and_revoked_authority_after_scan_and_preflight() {
        // Part A: mutations right after privacy scan completes (zero ls-remote, zero push).
        for case in [
            "pause",
            "epoch",
            "mode",
            "close_ticket",
            "move_ref",
            "local_only",
            "revoke_cli",
        ] {
            let (dir, hub, _rx) = test_hub().await;
            let lead_branch = "lead/push-after-scan";
            let fix =
                setup_push_fixture(dir.path(), &hub, lead_branch, &[("ok.rs", "fn ok(){}\n")]);
            let (cli_dev, cli_token) = hub.store.issue_local_cli_device_token("lead").unwrap();
            let hub_cb = hub.clone();
            let repo_cb = fix.repo.clone();
            let base_cb = fix.base_sha.clone();
            let dev_id = cli_dev.id.clone();
            let case_name = case;
            hub.set_delivery_push_test_hooks(Some(delivery_push::TestHooks {
                python_program: None,
                after_scan: Some(Arc::new(move || match case_name {
                    "pause" => {
                        hub_cb.store.set_pause(true, Some("paused".into())).unwrap();
                    }
                    "epoch" => {
                        hub_cb
                            .store
                            .set_project_control_state(
                                repo_cb.to_str().unwrap(),
                                polyclave_store::ControlMode::ExternalHub,
                                Some(2),
                                Some("new-lead"),
                            )
                            .unwrap();
                    }
                    "mode" => {
                        hub_cb
                            .store
                            .set_project_control_state(
                                repo_cb.to_str().unwrap(),
                                polyclave_store::ControlMode::InternalHub,
                                Some(2),
                                None,
                            )
                            .unwrap();
                    }
                    "close_ticket" => {
                        hub_cb
                            .store
                            .write(|db| {
                                db.execute(
                                    "UPDATE tickets SET status='done' WHERE id='t-push'",
                                    [],
                                )?;
                                Ok(())
                            })
                            .unwrap();
                    }
                    "move_ref" => {
                        git_cmd(
                            &repo_cb,
                            &["update-ref", "refs/heads/lead/push-after-scan", &base_cb],
                        );
                    }
                    "local_only" => {
                        hub_cb
                            .store
                            .set_review_policy(
                                polyclave_proto::ReviewMode::Off,
                                Vec::new(),
                                2,
                                polyclave_proto::ScmPolicy::LocalOnly,
                            )
                            .unwrap();
                    }
                    "revoke_cli" => {
                        hub_cb.store.revoke_paired_device(&dev_id).unwrap();
                    }
                    _ => unreachable!(),
                })),
            }));
            let app = production_router(&hub);
            let (status, text, body) = read_json(
                app.oneshot(post_with_token(
                    "/api/tickets/t-push/delivery-push",
                    &cli_token,
                    push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2),
                ))
                .await
                .unwrap(),
            )
            .await;
            let expected_status = if case == "revoke_cli" {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::CONFLICT
            };
            assert_eq!(status, expected_status, "after_scan case={case}: {text}");
            assert_eq!(body["push_attempted"], false, "case={case}");
            assert_eq!(body["remote_confirmed"], false, "case={case}");
            assert_eq!(
                fix.pusher.ls_remote_calls.load(Ordering::SeqCst),
                0,
                "case={case}"
            );
            assert_eq!(
                fix.pusher.push_calls.load(Ordering::SeqCst),
                0,
                "case={case}"
            );
            assert_eq!(
                remote_tip(&fix.bare_remote, &format!("refs/heads/{lead_branch}")),
                None,
                "case={case}"
            );
            hub.close().await;
        }

        // Part B: mutations during slow ls-remote preflight (ls-remote=1, before_send=1, push=0).
        for case in [
            "revoke_cli",
            "restrict_cli",
            "pause",
            "epoch",
            "move_ref",
            "close_ticket",
            "mismatch_gate",
            "revoke_already_published",
        ] {
            let (dir, hub, _rx) = test_hub().await;
            let lead_branch = "lead/push-slow-preflight";
            let fix =
                setup_push_fixture(dir.path(), &hub, lead_branch, &[("ok.rs", "fn ok(){}\n")]);
            if case == "revoke_already_published" {
                git_cmd(
                    &fix.repo,
                    &[
                        "push",
                        fix.bare_remote.to_str().unwrap(),
                        &format!("{}:refs/heads/{lead_branch}", fix.c1_sha),
                    ],
                );
            }
            let (cli_dev, cli_token) = hub.store.issue_local_cli_device_token("lead").unwrap();
            let barrier = PreflightBarrier::new();
            fix.pusher.set_barrier("org/repo", barrier.clone());
            let app = production_router(&hub);
            let payload = push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2);
            let entered = barrier.entered.notified();
            let req_task = tokio::spawn(async move {
                let res = app
                    .oneshot(post_with_token(
                        "/api/tickets/t-push/delivery-push",
                        &cli_token,
                        payload,
                    ))
                    .await
                    .unwrap();
                read_json(res).await
            });
            entered.await;

            match case {
                "revoke_cli" | "revoke_already_published" => {
                    hub.store.revoke_paired_device(&cli_dev.id).unwrap();
                }
                "restrict_cli" => {
                    hub.store
                        .restrict_paired_device(&cli_dev.id, vec!["hub".into()])
                        .unwrap();
                }
                "pause" => {
                    hub.store.set_pause(true, Some("paused".into())).unwrap();
                }
                "epoch" => {
                    hub.store
                        .set_project_control_state(
                            fix.repo.to_str().unwrap(),
                            polyclave_store::ControlMode::ExternalHub,
                            Some(2),
                            Some("new-lead"),
                        )
                        .unwrap();
                }
                "move_ref" => {
                    git_cmd(
                        &fix.repo,
                        &[
                            "update-ref",
                            &format!("refs/heads/{lead_branch}"),
                            &fix.base_sha,
                        ],
                    );
                }
                "close_ticket" => {
                    hub.store
                        .write(|db| {
                            db.execute("UPDATE tickets SET status='done' WHERE id='t-push'", [])?;
                            Ok(())
                        })
                        .unwrap();
                }
                "mismatch_gate" => {
                    hub.store
                        .create_job_branch_pr_gate(
                            polyclave_store::NewJobBranchPrGate {
                                run_id: "rb2000001".into(),
                                ticket_id: "t-push".into(),
                                repo_slug: "org/other".into(),
                                job_branch: lead_branch.into(),
                                base_branch: "main".into(),
                                base_sha: fix.base_sha.clone(),
                                head_sha: fix.c1_sha.clone(),
                                touched_paths: vec!["ok.rs".into()],
                            },
                            Some("daily_heterogeneous".into()),
                            Some(polyclave_proto::ScmPolicy::SingleAccount),
                            None,
                        )
                        .unwrap();
                }
                _ => unreachable!(),
            }
            barrier.release.notify_waiters();

            let (status, text, body) = req_task.await.unwrap();
            let expected_status = match case {
                "revoke_cli" | "restrict_cli" | "revoke_already_published" => StatusCode::FORBIDDEN,
                _ => StatusCode::CONFLICT,
            };
            assert_eq!(status, expected_status, "preflight case={case}: {text}");
            assert_eq!(body["push_attempted"], false, "case={case}");
            assert_eq!(body["remote_confirmed"], false, "case={case}");
            assert_eq!(
                fix.pusher.ls_remote_calls.load(Ordering::SeqCst),
                1,
                "case={case}"
            );
            assert_eq!(
                fix.pusher.before_send_calls.load(Ordering::SeqCst),
                1,
                "case={case}"
            );
            assert_eq!(
                fix.pusher.push_calls.load(Ordering::SeqCst),
                0,
                "case={case}"
            );
            if case != "revoke_already_published" {
                assert_eq!(
                    remote_tip(&fix.bare_remote, &format!("refs/heads/{lead_branch}")),
                    None,
                    "case={case}"
                );
            }
            hub.close().await;
        }
    }

    #[tokio::test]
    async fn delivery_push_serializes_competing_requests_per_destination() {
        // 1. Same destination: second request waits until first finishes, sees already_published.
        let (dir, hub, _rx) = test_hub().await;
        let lead_branch = "lead/push-serial";
        let fix = setup_push_fixture(dir.path(), &hub, lead_branch, &[("ok.rs", "fn ok(){}\n")]);
        let barrier = PreflightBarrier::new();
        fix.pusher.set_barrier("org/repo", barrier.clone());
        let app = production_router(&hub);
        let payload = push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2);

        let app1 = app.clone();
        let p1 = payload.clone();
        let entered = barrier.entered.notified();
        let t1 = tokio::spawn(async move {
            read_json(
                app1.oneshot(post_with_token(
                    "/api/tickets/t-push/delivery-push",
                    "owner",
                    p1,
                ))
                .await
                .unwrap(),
            )
            .await
        });
        entered.await;

        let app2 = app.clone();
        let t2 = tokio::spawn(async move {
            read_json(
                app2.oneshot(post_with_token(
                    "/api/tickets/t-push/delivery-push",
                    "owner",
                    payload,
                ))
                .await
                .unwrap(),
            )
            .await
        });
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fix.pusher.active_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fix.pusher.max_active_calls.load(Ordering::SeqCst), 1);

        barrier.release.notify_waiters();
        let (s1, tx1, b1) = t1.await.unwrap();
        let (s2, tx2, b2) = t2.await.unwrap();
        assert_eq!(s1, StatusCode::OK, "t1={tx1}");
        assert_eq!(s2, StatusCode::OK, "t2={tx2}");
        assert_eq!(b1["status"], "pushed");
        assert_eq!(b2["status"], "already_published");
        assert_eq!(fix.pusher.max_active_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fix.pusher.push_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fix.pusher.ls_remote_calls.load(Ordering::SeqCst), 3);
        hub.close().await;

        // 2. Different destinations: blocked push to org/repo-a does not block org/repo-b.
        let (dir, hub, _rx) = test_hub().await;
        let shared = Arc::new(IsolatedBareRemotePusher::default());
        let fix_a = setup_named_push_fixture(
            dir.path(),
            &hub,
            PushFixtureSpec {
                prefix: "dpa",
                ticket_id: "t-a",
                hub_session_id: "hub-a",
                lead_branch: "lead/push-a",
                slug: "org/repo-a",
                origin_url: Some("https://github.com/org/repo-a.git"),
                files: &[("a.rs", "fn a(){}\n")],
            },
            shared.clone(),
        );
        let fix_b = setup_named_push_fixture(
            dir.path(),
            &hub,
            PushFixtureSpec {
                prefix: "dpb",
                ticket_id: "t-b",
                hub_session_id: "hub-b",
                lead_branch: "lead/push-b",
                slug: "org/repo-b",
                origin_url: Some("https://github.com/org/repo-b.git"),
                files: &[("b.rs", "fn b(){}\n")],
            },
            shared.clone(),
        );
        let barrier_a = PreflightBarrier::new();
        shared.set_barrier("org/repo-a", barrier_a.clone());
        let app = production_router(&hub);
        let entered_a = barrier_a.entered.notified();
        let app_a = app.clone();
        let pay_a = push_payload("lead/push-a", &fix_a.c1_sha, &fix_a.base_sha, 2);
        let task_a = tokio::spawn(async move {
            read_json(
                app_a
                    .oneshot(post_with_token(
                        "/api/tickets/t-a/delivery-push",
                        "owner",
                        pay_a,
                    ))
                    .await
                    .unwrap(),
            )
            .await
        });
        entered_a.await;

        let (sb, txb, bb) = read_json(
            app.oneshot(post_with_token(
                "/api/tickets/t-b/delivery-push",
                "owner",
                push_payload("lead/push-b", &fix_b.c1_sha, &fix_b.base_sha, 2),
            ))
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(
            sb,
            StatusCode::OK,
            "repo-b must finish while repo-a waits: {txb}"
        );
        assert_eq!(bb["status"], "pushed");
        assert_eq!(bb["repo_slug"], "org/repo-b");

        barrier_a.release.notify_waiters();
        let (sa, txa, ba) = task_a.await.unwrap();
        assert_eq!(sa, StatusCode::OK, "repo-a={txa}");
        assert_eq!(ba["status"], "pushed");
        assert_eq!(ba["repo_slug"], "org/repo-a");
        assert_eq!(shared.max_active_calls.load(Ordering::SeqCst), 2);
        hub.close().await;
    }

    #[tokio::test]
    async fn delivery_push_sanitizes_transport_errors_and_rejects_mismatched_confirmation() {
        let (dir, hub, _rx) = test_hub().await;
        let lead_branch = "lead/push-sanitize";
        let fix = setup_push_fixture(dir.path(), &hub, lead_branch, &[("ok.rs", "fn ok(){}\n")]);
        let app = production_router(&hub);
        let path = "/api/tickets/t-push/delivery-push";
        let payload = push_payload(lead_branch, &fix.c1_sha, &fix.base_sha, 2);

        let sentinel = "ghs_not_real_sentinel_value_42";
        for (err, expected_status, expected_code, expected_attempted) in [
            (
                CandidatePushError {
                    kind: CandidatePushErrorKind::AmbiguousTransport,
                    reason: "push failed or timed out without confirmed remote state",
                    push_attempted: true,
                    observed_tips: Some(CandidateRemoteTips {
                        main_sha: Some(format!("https://user:{sentinel}@example.invalid/r.git")),
                        candidate_sha: Some(fix.c1_sha.clone()),
                    }),
                },
                StatusCode::BAD_GATEWAY,
                "ambiguous_transport",
                true,
            ),
            (
                CandidatePushError {
                    kind: CandidatePushErrorKind::TimedOut,
                    reason: "git command timed out",
                    push_attempted: true,
                    observed_tips: None,
                },
                StatusCode::GATEWAY_TIMEOUT,
                "timed_out",
                true,
            ),
            (
                CandidatePushError {
                    kind: CandidatePushErrorKind::CredentialUnavailable,
                    reason: "publish credential is unavailable",
                    push_attempted: false,
                    observed_tips: None,
                },
                StatusCode::SERVICE_UNAVAILABLE,
                "credential_unavailable",
                false,
            ),
        ] {
            *fix.pusher.forced_error.lock().unwrap() = Some(err);
            let (status, text, body) = read_json(
                app.clone()
                    .oneshot(post_with_token(path, "owner", payload.clone()))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(status, expected_status, "body={text}");
            assert_eq!(body["code"], expected_code);
            assert_eq!(body["push_attempted"], expected_attempted);
            assert_eq!(body["remote_confirmed"], false);
            assert_eq!(body["publish_authorized"], false);
            assert_eq!(body["merge_approved"], false);
            assert!(!text.contains(sentinel), "leaked sentinel in {text}");
            assert!(body.get("observed_main_sha").is_none());
        }

        // Mismatched transport confirmation fails closed with protocol_error.
        *fix.pusher.forced_outcome.lock().unwrap() = Some(CandidatePushOutcome {
            status: CandidatePushStatus::Pushed,
            repo_slug: "org/other".into(),
            lead_branch: lead_branch.into(),
            candidate_ref: format!("refs/heads/{lead_branch}"),
            remote_main_sha: fix.base_sha.clone(),
            remote_candidate_sha: fix.c1_sha.clone(),
            push_attempted: true,
        });
        let (status, text, body) = read_json(
            app.oneshot(post_with_token(path, "owner", payload))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "body={text}");
        assert_eq!(body["code"], "protocol_error");
        assert_eq!(body["reason"], "protocol_mismatch");
        assert_eq!(body["remote_confirmed"], false);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        hub.close().await;
    }
}
