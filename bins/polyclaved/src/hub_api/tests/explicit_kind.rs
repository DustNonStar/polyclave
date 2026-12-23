//! An explicit gate kind at admission, through `POST /api/pr-gates/{id}/run`
//! and the Hub tool `run_pr_gate`.
use super::*;
use polyclave_proto::{PrGateDto, PrGateKind, PrGateStatus, ScmPolicy};

const JOB: &str = "lead/explicit-kind";

struct Fixture {
    _dir: tempfile::TempDir,
    hub: Hub,
    /// Based on `main`.
    main_run: String,
    /// Based on the job branch.
    lead_run: String,
    main_sha: String,
    first_sha: String,
    job_sha: String,
}

/// Two verified Runs of one job. Hosted Runs carry a GitHub origin.
async fn fixture(policy: ScmPolicy) -> Fixture {
    let (dir, hub, _rx) = test_hub().await;
    let (_, main_run, lead_run, main_sha, first_sha, job_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, JOB);
    if policy != ScmPolicy::LocalOnly {
        let runs = [main_run.clone(), lead_run.clone()];
        hub.store
            .write(move |db| {
                for run in &runs {
                    polyclave_store::insert_run_origin_snapshot(
                        db,
                        run,
                        &polyclave_store::OriginSnapshot {
                            urls: vec!["https://github.com/org/repo.git".into()],
                            push_urls: vec![],
                        },
                    )?;
                }
                Ok(())
            })
            .unwrap();
        hub.set_scm(Arc::new(MockScmClient {
            state: Arc::new(MockScmState::default()),
            polled: None,
        }));
        hub.set_pusher(Arc::new(MockPusher::new()));
    }
    hub.store
        .set_review_policy(ReviewMode::DailyHeterogeneous, vec![], 2, policy)
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    Fixture {
        _dir: dir,
        hub,
        main_run,
        lead_run,
        main_sha,
        first_sha,
        job_sha,
    }
}

async fn post(hub: &Hub, target: &str, body: Value) -> (StatusCode, Value) {
    let response = daemon_router(hub)
        .oneshot(authed_post(&format!("/api/pr-gates/{target}/run"), body))
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes).into_owned()));
    (status, body)
}

/// Opens a gate and returns the stored row once its review has ended.
async fn admitted(hub: &Hub, target: &str, body: Value) -> PrGateDto {
    let (status, reply) = post(hub, target, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}: {reply}");
    let id = reply["id"].as_str().unwrap();
    hub.wait_pr_gate(id).await;
    let gate = hub.store.pr_gate(id).unwrap();
    assert_eq!(reply["kind"], json!(gate.kind), "{body}");
    gate
}

/// The request is refused for `reason` and leaves every gate row as it was.
async fn refused(hub: &Hub, target: &str, body: Value, reason: &str) {
    let before = hub.store.list_pr_gates().unwrap();
    let (status, reply) = post(hub, target, body.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {reply}");
    assert!(
        reply["message"]
            .as_str()
            .is_some_and(|m| m.contains(reason)),
        "{body}: {reply}"
    );
    assert_eq!(hub.store.list_pr_gates().unwrap(), before, "{body}");
}

fn assert_job_gate(gate: &PrGateDto, f: &Fixture) {
    assert_eq!(gate.kind, PrGateKind::JobBranch);
    assert_eq!(gate.job_branch.as_deref(), Some(JOB));
    assert_eq!(gate.branch, JOB);
    assert_eq!(gate.base_branch.as_deref(), Some("main"));
    assert_eq!((&gate.base_sha, &gate.head_sha), (&f.main_sha, &f.job_sha));
}

#[tokio::test]
async fn explicit_kind_job_branch_is_recorded() {
    for (from_main, body) in [
        (false, json!({"kind": "job_branch"})),
        (false, json!({"kind": "job_branch", "branch": JOB})),
        (true, json!({"kind": "job_branch", "job_branch": JOB})),
    ] {
        let f = fixture(ScmPolicy::LocalOnly).await;
        let run = if from_main { &f.main_run } else { &f.lead_run };
        assert_job_gate(&admitted(&f.hub, run, body).await, &f);
        f.hub.close().await;
    }
}

#[tokio::test]
async fn explicit_kind_per_run_on_a_lead_run_is_not_forced_to_job_branch() {
    for policy in [ScmPolicy::LocalOnly, ScmPolicy::SingleAccount] {
        let f = fixture(policy).await;
        let gate = admitted(&f.hub, &f.lead_run, json!({"kind": "per_run"})).await;
        assert_eq!(gate.kind, PrGateKind::PerRun);
        assert_eq!(gate.job_branch, None);
        assert_eq!(gate.branch, format!("polyclave/{}", f.lead_run));
        // The Run's own range, not the whole job.
        assert_eq!(gate.base_branch.as_deref(), Some(JOB));
        assert_eq!((&gate.base_sha, &gate.head_sha), (&f.first_sha, &f.job_sha));
        assert_eq!(gate.scm_policy, Some(policy));
        f.hub.close().await;
    }
}

#[tokio::test]
async fn explicit_kind_contradictions_create_no_gate() {
    let f = fixture(ScmPolicy::LocalOnly).await;
    let per_run = "kind per_run cannot carry";
    let not_lead = "job branch must start with lead/";
    for run in [&f.main_run, &f.lead_run] {
        for (body, reason) in [
            (json!({"kind": "per_run", "job_branch": JOB}), per_run),
            (json!({"kind": "per_run", "branch": JOB}), per_run),
            (
                json!({"kind": "job_branch", "branch": "feature/x"}),
                not_lead,
            ),
            (
                json!({"kind": "job_branch", "job_branch": "feature/x"}),
                not_lead,
            ),
            (
                json!({"kind": "job_branch", "job_branch": JOB, "review_mode": "off"}),
                "job-branch gates require a reviewer",
            ),
        ] {
            refused(&f.hub, run, body, reason).await;
        }
    }
    // Neither the request nor the Run names a job branch.
    refused(&f.hub, &f.main_run, json!({"kind": "job_branch"}), not_lead).await;
    assert!(f.hub.store.list_pr_gates().unwrap().is_empty());
    f.hub.close().await;
}

#[tokio::test]
async fn explicit_kind_mismatch_does_not_touch_the_existing_gate() {
    const MISMATCH: &str = "kind does not match the existing PR gate";
    let f = fixture(ScmPolicy::LocalOnly).await;
    let job = admitted(&f.hub, &f.lead_run, json!({"kind": "job_branch"})).await;
    let single = admitted(&f.hub, &f.main_run, json!({"kind": "per_run"})).await;
    // The one status from which a job gate can really be resumed.
    f.hub
        .store
        .write({
            let id = job.id.clone();
            move |db| {
                db.execute(
                    "UPDATE pr_gates SET status='awaiting_checks' WHERE id=?1",
                    [&id],
                )?;
                Ok(())
            }
        })
        .unwrap();
    assert_eq!(
        f.hub.store.pr_gate(&job.id).unwrap().status,
        PrGateStatus::AwaitingChecks
    );
    // Named by the path, then by resume_gate_id on the Run's path.
    for (target, body) in [
        (&job.id, json!({"kind": "per_run"})),
        (&single.id, json!({"kind": "job_branch"})),
        (&single.id, json!({"kind": "job_branch", "job_branch": JOB})),
        (
            &f.lead_run,
            json!({"kind": "per_run", "resume_gate_id": job.id}),
        ),
        (
            &f.lead_run,
            json!({"kind": "job_branch", "resume_gate_id": single.id}),
        ),
    ] {
        refused(&f.hub, target, body, MISMATCH).await;
    }
    f.hub.close().await;
}

#[tokio::test]
async fn omitted_explicit_kind_keeps_the_inferred_default() {
    for policy in [ScmPolicy::LocalOnly, ScmPolicy::SingleAccount] {
        for body in [json!({}), json!({"kind": null})] {
            let f = fixture(policy).await;
            assert_job_gate(&admitted(&f.hub, &f.lead_run, body.clone()).await, &f);
            let single = admitted(&f.hub, &f.main_run, body).await;
            assert_eq!(single.kind, PrGateKind::PerRun);
            assert_eq!(single.job_branch, None);
            assert_eq!(single.branch, format!("polyclave/{}", f.main_run));
            assert_eq!(single.base_branch.as_deref(), Some("main"));
            assert_eq!(single.scm_policy, Some(policy));
            f.hub.close().await;
        }
    }
}

/// Calls `run_pr_gate` as the Hub session that owns the Run.
async fn call_gate_tool(f: &Fixture, run: &str, mut args: Value) -> Result<Value, Error> {
    let repo = f.hub.runs.get(run).unwrap().repo_cwd;
    let scope = ToolScope::new(0, "hub", "hub", &repo);
    args["run_id"] = json!(run);
    f.hub.call_tool(&scope, "run_pr_gate", args).await
}

#[test]
fn explicit_kind_is_in_the_run_pr_gate_tool_schema() {
    let tools = tool_list(true);
    let gate = tools.iter().find(|t| t["name"] == "run_pr_gate").unwrap();
    assert_eq!(
        gate["inputSchema"]["properties"]["kind"],
        json!({"type": "string", "enum": ["per_run", "job_branch"]})
    );
    assert_eq!(gate["inputSchema"]["required"], json!(["run_id"]));
}

#[tokio::test]
async fn explicit_kind_is_forwarded_by_the_run_pr_gate_tool() {
    for (from_main, args, kind) in [
        (false, json!({"kind": "per_run"}), PrGateKind::PerRun),
        (false, json!({"kind": "job_branch"}), PrGateKind::JobBranch),
        (
            true,
            json!({"kind": "job_branch", "job_branch": JOB}),
            PrGateKind::JobBranch,
        ),
        // Omitted: the inferred defaults.
        (false, json!({}), PrGateKind::JobBranch),
        (true, json!({}), PrGateKind::PerRun),
    ] {
        let f = fixture(ScmPolicy::LocalOnly).await;
        let run = if from_main { &f.main_run } else { &f.lead_run };
        let reply = call_gate_tool(&f, run, args.clone()).await.unwrap();
        let id = reply["id"].as_str().unwrap();
        f.hub.wait_pr_gate(id).await;
        let gate = f.hub.store.pr_gate(id).unwrap();
        assert_eq!(reply["kind"], json!(kind), "{args}");
        if kind == PrGateKind::JobBranch {
            assert_job_gate(&gate, &f);
        } else {
            assert_eq!(gate.kind, PrGateKind::PerRun, "{args}");
            assert_eq!(gate.job_branch, None);
            assert_eq!(gate.branch, format!("polyclave/{run}"));
        }
        f.hub.close().await;
    }
}

#[tokio::test]
async fn explicit_kind_invalid_or_contradictory_is_refused_by_the_run_pr_gate_tool() {
    let f = fixture(ScmPolicy::LocalOnly).await;
    for kind in [
        json!("bogus"),
        json!("PerRun"),
        json!(""),
        json!(1),
        json!(["per_run"]),
    ] {
        let result = call_gate_tool(&f, &f.lead_run, json!({"kind": kind})).await;
        assert!(matches!(result, Err(Error::Policy)), "{kind}: {result:?}");
    }
    let per_run = "kind per_run cannot carry";
    for (run, args, reason) in [
        (
            &f.lead_run,
            json!({"kind": "per_run", "job_branch": JOB}),
            per_run,
        ),
        (
            &f.lead_run,
            json!({"kind": "per_run", "branch": JOB}),
            per_run,
        ),
        (
            &f.main_run,
            json!({"kind": "job_branch"}),
            "job branch must start with lead/",
        ),
    ] {
        let err = call_gate_tool(&f, run, args.clone()).await.unwrap_err();
        assert!(
            matches!(&err, Error::Refused(m) if m.contains(reason)),
            "{args}: {err}"
        );
    }
    assert!(f.hub.store.list_pr_gates().unwrap().is_empty());

    // An existing gate of the other kind stays as it was.
    let job = admitted(&f.hub, &f.lead_run, json!({"kind": "job_branch"})).await;
    let before = f.hub.store.list_pr_gates().unwrap();
    let args = json!({"kind": "per_run", "resume_gate_id": job.id});
    let err = call_gate_tool(&f, &f.lead_run, args).await.unwrap_err();
    assert!(
        matches!(&err, Error::Refused(m) if m.contains("kind does not match the existing PR gate")),
        "{err}"
    );
    assert_eq!(f.hub.store.list_pr_gates().unwrap(), before);
    f.hub.close().await;
}
