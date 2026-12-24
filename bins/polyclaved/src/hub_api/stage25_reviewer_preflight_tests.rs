//! S25-14: every reviewer seat is checked before the first one is called.
//! The gates run through the real routes and tool dispatch with offline fake
//! CLIs that log each start, so an early call shows up as a line in `calls`.
use super::tests::*;
use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use polyclave_proto::{PrGateStatus, RolePresetDto, ScmPolicy};
use std::os::unix::fs::PermissionsExt;
use tower::ServiceExt;

const POLICY: &str = "/api/settings/review-policy";
const PRESETS: &str = "/api/settings/role-presets";
const DEEPSEEK: &str = "deepseek-official/deepseek-flash";
const MEDIUM: Option<ReasoningEffort> = Some(ReasoningEffort::Medium);
const HIGH: Option<ReasoningEffort> = Some(ReasoningEffort::High);

fn spec(vendor: Vendor, model: &str, reasoning_effort: Option<ReasoningEffort>) -> ReviewerSpec {
    ReviewerSpec {
        vendor,
        model: model.into(),
        reasoning_effort,
    }
}

fn claude() -> ReviewerSpec {
    spec(Vendor::Claude, "claude-sonnet-4-6", HIGH)
}

fn mcode() -> ReviewerSpec {
    spec(Vendor::Mcode, "MiniMax-M4", None)
}

fn bad_dsh() -> ReviewerSpec {
    spec(Vendor::Dsh, DEEPSEEK, MEDIUM)
}

fn seat(spec: &ReviewerSpec) -> RolePresetDto {
    RolePresetDto {
        role: AgentRole::CouncilSeat,
        vendor: spec.vendor,
        model: Some(spec.model.clone()),
        reasoning_effort: spec.reasoning_effort,
        updated_at: String::new(),
    }
}

fn reviewer_preset(spec: &ReviewerSpec) -> RolePresetDto {
    RolePresetDto {
        role: AgentRole::Reviewer,
        ..seat(spec)
    }
}

fn executable(path: PathBuf, script: String) -> PathBuf {
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

/// A minimal ACP agent that answers its prompt with REPLY.
const ACP_AGENT: &str = r#"
mode = {"configOptions": [{"id": "permissionMode", "currentValue": "default", "options": [{"value": "default"}]}]}
for line in sys.stdin:
    m = json.loads(line)
    method, result = m.get("method"), {}
    if method == "initialize":
        result = {"protocolVersion": 1}
    elif method == "session/new":
        result = {"sessionId": "s-1", **mode}
    elif method == "session/set_config_option":
        result = mode
    elif method == "session/prompt":
        update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": REPLY}}
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s-1", "update": update}}), flush=True)
        result = {"stopReason": "end_turn"}
    if "id" in m:
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": result}), flush=True)
"#;

struct Fixture {
    dir: tempfile::TempDir,
    hub: Hub,
    run: String,
    calls: PathBuf,
    scm: Arc<MockScmState>,
    pusher: Arc<MockPusher>,
}

impl Fixture {
    async fn new() -> Self {
        let (dir, hub, _rx) = test_hub().await;
        let (run, _, _) = setup_git_run_fixture(dir.path(), &hub);
        Self::with_run(dir, hub, run, "src/lib.rs")
    }

    fn with_run(dir: tempfile::TempDir, hub: Hub, run: String, file: &str) -> Self {
        let calls = dir.path().join("calls.log");
        let reply = json!({
            "verdict": "approve", "comments": COMPLETE_TEST_REVIEW_REPORT, "files": [file],
        })
        .to_string();
        let dsh = json!({
            "type": "final", "sessionId": "s", "reason": {"kind": "completed"}, "text": reply,
        });
        let delta = json!({"type": "stream_event", "event": {
            "type": "content_block_delta", "delta": {"type": "text_delta", "text": reply},
        }});
        let done = json!({"type": "result", "is_error": false, "subtype": "success"});
        let cli = |name: &str, lines: &[&Value]| {
            let path = dir.path().join(format!("fake-{name}"));
            let mut script = format!(
                "#!/bin/sh\necho {name} >> \"{}\"\ncat > /dev/null\n",
                calls.display()
            );
            for line in lines {
                script.push_str(&format!("printf '%s\\n' '{line}'\n"));
            }
            executable(path, script)
        };
        let agent = |name: &str| {
            let head = format!(
                "#!/usr/bin/env python3\nimport json, sys\nREPLY = {reply:?}\nwith open({calls:?}, 'a') as log:\n    log.write('{name}\\n')\n"
            );
            executable(dir.path().join(format!("fake-{name}")), head + ACP_AGENT)
        };
        let cli_overrides = vec![
            (Vendor::Claude, cli("claude", &[&delta, &done])),
            (Vendor::Dsh, cli("dsh", &[&dsh])),
            (Vendor::Agy, agent("agy")),
            (Vendor::Mcode, agent("mcode")),
            // Never the machine's own codex.
            (Vendor::Codex, dir.path().join("missing-codex")),
        ];
        set_dsh_user_patch_for_tests(dir.path(), None);
        hub.set_reviewer(Arc::new(HostReviewerExecutor {
            store: hub.store.clone(),
            state: dir.path().to_path_buf(),
            cli_overrides,
        }));
        let scm = Arc::new(MockScmState::default());
        hub.set_scm(Arc::new(MockScmClient {
            state: scm.clone(),
            polled: None,
        }));
        let pusher = Arc::new(MockPusher::new());
        hub.set_pusher(pusher.clone());
        Self {
            dir,
            hub,
            run,
            calls,
            scm,
            pusher,
        }
    }

    /// Confinement and sign-in for the ACP vendors, as a prepared host has them.
    fn ready_for_acp(&self) {
        let state = self.dir.path();
        set_one_shot_isolation_for_tests(state, Some(Arc::new(PassThroughOneShotIsolation)));
        let home = polyclave_adapters::mcode_reviewer_data_dir(state).unwrap();
        std::fs::write(home.join("auth.json"), "{}").unwrap();
    }

    /// Saves as an older version did, without the HTTP validation.
    fn store_policy(&self, mode: ReviewMode, seats: &[ReviewerSpec], scm: ScmPolicy) {
        self.hub
            .store
            .set_review_policy(mode, seats.iter().map(seat).collect(), 1, scm)
            .unwrap();
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = daemon_router(&self.hub).oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn put(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::put(uri)
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.send(request).await
    }

    async fn save_seats(&self, seats: &[ReviewerSpec]) -> (StatusCode, Value) {
        let seats: Vec<_> = seats.iter().map(seat).collect();
        self.put(
            POLICY,
            json!({"mode": "token_saver_blind", "blind_seats": seats}),
        )
        .await
    }

    async fn run_gate(&self, body: Value) -> PrGateDto {
        let uri = format!("/api/pr-gates/{}/run", self.run);
        let (status, gate) = self.send(authed_post(&uri, body)).await;
        assert_eq!(status, StatusCode::OK, "{gate}");
        self.settled(gate["id"].as_str().unwrap()).await
    }

    async fn settled(&self, id: &str) -> PrGateDto {
        self.hub.wait_pr_gate(id).await;
        self.hub.store.pr_gate(id).unwrap()
    }

    fn started(&self) -> Vec<String> {
        std::fs::read_to_string(&self.calls)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn receipt(&self, gate: &PrGateDto) -> Value {
        let id = gate.id.clone();
        let raw: String = self
            .hub
            .store
            .read(move |db| {
                Ok(db.query_row(
                    "SELECT failure_receipt_json FROM pr_gates WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    /// The gate stopped before any seat, push, PR or merge, and says why
    /// without naming anything private.
    fn assert_refused(&self, gate: &PrGateDto, needles: &[&str]) {
        assert_eq!(self.started(), Vec::<String>::new(), "a seat was called");
        assert_eq!(gate.status, PrGateStatus::Escalated, "{gate:?}");
        assert!(gate.reviews.is_empty(), "{gate:?}");
        assert_eq!(gate.pr_number, None);
        assert!(self.pusher.pushed.lock().unwrap().is_empty());
        assert!(self.scm.submitted_reviews.lock().unwrap().is_empty());
        assert!(self.scm.enabled_nodes.lock().unwrap().is_empty());
        assert!(self.scm.merged_nodes.lock().unwrap().is_empty());
        let detail = gate.status_detail.as_deref().unwrap();
        for needle in needles {
            assert!(detail.contains(needle), "missing {needle:?}: {detail}");
        }
        self.assert_private(detail);
        self.assert_private(&self.receipt(gate).to_string());
    }

    fn assert_private(&self, text: &str) {
        let root = self.dir.path().to_str().unwrap();
        for private in [root, "/Users/", "fake-", "canary", "verified\""] {
            assert!(!text.contains(private), "{private:?} in {text}");
        }
    }
}

#[tokio::test]
async fn an_invalid_second_seat_stops_the_gate_before_the_first_call() {
    for effort in [ReasoningEffort::Medium, ReasoningEffort::Xhigh] {
        let f = Fixture::new().await;
        f.ready_for_acp();
        // A policy saved before this check existed still reaches the gate.
        f.store_policy(
            ReviewMode::TokenSaverBlind,
            &[mcode(), spec(Vendor::Dsh, DEEPSEEK, Some(effort))],
            ScmPolicy::SingleAccount,
        );
        let gate = f.run_gate(json!({})).await;
        f.assert_refused(
            &gate,
            &[
                "seat_index=1 vendor=dsh model=deepseek-official/deepseek-flash",
                "field=reasoning_effort",
                "allowed=low, high, max;",
                "category=invalid_combination",
                "remote_capability=not_checked",
            ],
        );
        let receipt = f.receipt(&gate);
        let record = receipt["evidence_refs"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|r| r.as_str()?.strip_prefix("reviewer_preflight:"))
            .expect("a structured record");
        let record: Value = serde_json::from_str(record).unwrap();
        for (key, value) in [
            ("seat_index", json!(1)),
            ("vendor", json!("dsh")),
            ("model", json!(DEEPSEEK)),
            ("reasoning_effort", json!(effort)),
            ("field", json!("reasoning_effort")),
            ("allowed", json!(["low", "high", "max"])),
            ("category", json!("invalid_combination")),
            ("reason_code", json!("unsupported_reasoning_effort")),
            ("remote_capability", json!("not_checked")),
        ] {
            assert_eq!(record[key], value, "{key}");
        }
        f.hub.close().await;
    }
}

async fn assert_a_valid_panel_runs(seats: [ReviewerSpec; 2], names: [&str; 2]) {
    let f = Fixture::new().await;
    f.ready_for_acp();
    let (status, body) = f.save_seats(&seats).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body.to_string().contains("verified"), "{body}");
    assert!(f.started().is_empty(), "saving must not start a CLI");

    f.store_policy(ReviewMode::TokenSaverBlind, &seats, ScmPolicy::LocalOnly);
    let gate = f.run_gate(json!({})).await;
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.reviews.len(), 2);
    let mut started = f.started();
    started.sort();
    assert_eq!(started, names);
    f.hub.close().await;
}

#[tokio::test]
async fn a_valid_acp_panel_is_saved_and_each_seat_is_called() {
    let agy = spec(Vendor::Agy, "gemini-4-neon-medium", MEDIUM);
    assert_a_valid_panel_runs([agy, mcode()], ["agy", "mcode"]).await;
}

/// mcode keeps its own home, so this one also runs inside a Worker sandbox.
#[tokio::test]
async fn a_valid_panel_of_one_vendor_is_saved_and_each_seat_is_called() {
    let other = spec(Vendor::Mcode, "MiniMax-M4-other", HIGH);
    assert_a_valid_panel_runs([mcode(), other], ["mcode", "mcode"]).await;
}

#[tokio::test]
async fn a_valid_cli_panel_is_saved_and_each_seat_is_called() {
    let dsh = spec(Vendor::Dsh, DEEPSEEK, HIGH);
    assert_a_valid_panel_runs([claude(), dsh], ["claude", "dsh"]).await;
}

#[tokio::test]
async fn a_temporary_override_is_checked_on_both_entries_and_does_not_inherit_the_preset() {
    // The saved preset is valid; the override is not. HTTP route.
    let f = Fixture::new().await;
    f.store_policy(ReviewMode::DailyHeterogeneous, &[], ScmPolicy::LocalOnly);
    let save = |f: &Fixture, spec: &ReviewerSpec| {
        f.hub
            .store
            .upsert_role_preset(reviewer_preset(spec))
            .unwrap()
    };
    save(&f, &claude());
    let bad = json!([{"vendor": "dsh", "model": DEEPSEEK, "reasoning_effort": "medium"}]);
    let gate = f.run_gate(json!({"reviewers": bad.clone()})).await;
    f.assert_refused(&gate, &["seat_index=0 vendor=dsh", "effort=medium"]);
    f.hub.close().await;

    // The same through the Hub tool.
    let f = Fixture::new().await;
    f.store_policy(ReviewMode::DailyHeterogeneous, &[], ScmPolicy::LocalOnly);
    save(&f, &claude());
    let repo = polyclave_os::canonical_real_path(&f.dir.path().join("repo")).unwrap();
    let scope = ToolScope::new(1, "hub", "hub", repo.to_str().unwrap());
    let args = json!({"run_id": f.run, "reviewers": bad});
    let started = f
        .hub
        .execute_tool(scope, "run_pr_gate".into(), args, Stop::default())
        .await
        .unwrap();
    let gate = f.settled(started["id"].as_str().unwrap()).await;
    f.assert_refused(&gate, &["seat_index=0 vendor=dsh", "effort=medium"]);
    f.hub.close().await;

    // A preset that is no longer valid stops the default gate...
    let f = Fixture::new().await;
    f.store_policy(ReviewMode::DailyHeterogeneous, &[], ScmPolicy::LocalOnly);
    save(&f, &bad_dsh());
    let gate = f.run_gate(json!({})).await;
    f.assert_refused(&gate, &["seat_index=0 vendor=dsh", "effort=medium"]);
    f.hub.close().await;

    // ...but not one whose own reviewer is valid.
    let f = Fixture::new().await;
    f.store_policy(ReviewMode::DailyHeterogeneous, &[], ScmPolicy::LocalOnly);
    save(&f, &bad_dsh());
    f.ready_for_acp();
    let good = json!([{"vendor": "mcode", "model": "MiniMax-M4"}]);
    let gate = f.run_gate(json!({"reviewers": good})).await;
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(f.started(), ["mcode"]);
    f.hub.close().await;
}

#[tokio::test]
async fn a_seat_added_by_the_candidate_risk_is_checked_before_the_first_call() {
    let f = Fixture::new().await;
    f.ready_for_acp();
    f.store_policy(ReviewMode::DailyHeterogeneous, &[], ScmPolicy::LocalOnly);
    // Admission sees a low-risk change and selects one seat. The repository's
    // own sensitive paths add the second seat when the candidate is prepared.
    f.hub
        .store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO repo_scm_settings(repo_slug,updated_at,extra_sensitive_paths)
                 VALUES('local/repo','now','[\"src/\"]')",
            )?;
            Ok(())
        })
        .unwrap();
    let gate = f
        .run_gate(json!({"reviewers": [
            {"vendor": "mcode", "model": "MiniMax-M4"},
            {"vendor": "dsh", "model": DEEPSEEK, "reasoning_effort": "medium"},
        ]}))
        .await;
    f.assert_refused(
        &gate,
        &["refused 1 of 2 seat(s)", "seat_index=1 vendor=dsh"],
    );
    f.hub.close().await;
}

#[tokio::test]
async fn a_recovered_job_branch_gate_checks_its_seats_again() {
    let (dir, hub, _rx) = test_hub().await;
    let (_, _, run, ..) = setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/preflight");
    let f = Fixture::with_run(dir, hub, run, "src/lib.rs");
    f.ready_for_acp();
    f.store_policy(
        ReviewMode::TokenSaverBlind,
        &[mcode(), bad_dsh()],
        ScmPolicy::LocalOnly,
    );
    let prepared = f.hub.prepare_pr_gate_run(PrGateRunInputs {
        kind: Some(polyclave_proto::PrGateKind::JobBranch),
        target_id: f.run.clone(),
        resume_gate_id: None,
        ticket_id: None,
        repo_cwd: None,
        hub_session_id: None,
        repo_slug: None,
        branch: Some("lead/preflight".into()),
        job_branch: Some("lead/preflight".into()),
        head_sha: None,
        pr_title: None,
        pr_body: None,
        is_high_risk: None,
        reviewers: None,
        review_mode: None,
        work_list: None,
    });
    let Ok((request, ..)) = prepared else {
        panic!("the job branch must be admissible");
    };
    // Admitted, then the daemon stopped before the gate ran.
    let (gate, _) = admit_pr_gate(&f.hub.store, &request).unwrap();
    assert_eq!(gate.status, PrGateStatus::Pending);
    f.hub.recover_job_branch_gates().await;
    let gate = f.settled(&gate.id).await;
    f.assert_refused(&gate, &["seat_index=1 vendor=dsh", "effort=medium"]);
    f.hub.close().await;
}

#[tokio::test]
async fn an_invalid_saved_seat_is_refused_and_the_old_policy_stays() {
    let f = Fixture::new().await;
    assert_eq!(f.save_seats(&[claude()]).await.0, StatusCode::OK);
    let before = f.hub.store.get_review_policy().unwrap();
    for (bad, needles) in [
        (
            bad_dsh(),
            ["field=reasoning_effort", "allowed=low, high, max;"],
        ),
        (
            spec(Vendor::Dsh, "deepseek-official/", HIGH),
            ["field=model", "allowed=default, model, provider/model;"],
        ),
    ] {
        let (status, body) = f.save_seats(&[claude(), bad]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["code"], "invalid_request");
        let message = body["message"].as_str().unwrap();
        assert!(message.contains("seat_index=1 vendor=dsh"), "{message}");
        for needle in needles {
            assert!(message.contains(needle), "missing {needle:?}: {message}");
        }
        f.assert_private(message);
        assert_eq!(f.hub.store.get_review_policy().unwrap(), before);
    }
    assert!(f.started().is_empty());
    f.hub.close().await;
}

#[tokio::test]
async fn an_invalid_reviewer_preset_is_refused_and_the_old_preset_stays() {
    let f = Fixture::new().await;
    let good = json!(reviewer_preset(&claude()));
    assert_eq!(f.put(PRESETS, good).await.0, StatusCode::OK);
    let before = f.hub.store.get_role_presets().unwrap();
    let bad = reviewer_preset(&bad_dsh());
    let (status, body) = f.put(PRESETS, json!(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let message = body["message"].as_str().unwrap();
    assert!(message.contains("field=reasoning_effort"), "{message}");
    assert!(message.contains("allowed=low, high, max;"), "{message}");
    f.assert_private(message);
    assert_eq!(f.hub.store.get_role_presets().unwrap(), before);
    // Only the Reviewer role is a gate seat.
    let worker = RolePresetDto {
        role: AgentRole::Worker,
        ..bad
    };
    assert_eq!(f.put(PRESETS, json!(worker)).await.0, StatusCode::OK);
    assert!(f.started().is_empty());
    f.hub.close().await;
}

#[tokio::test]
async fn a_host_condition_that_fails_for_the_second_seat_stops_the_first() {
    let agy = spec(Vendor::Agy, "gemini-4-neon-medium", MEDIUM);
    let dsh = spec(Vendor::Dsh, DEEPSEEK, HIGH);
    for (case, seat, needles) in [
        (
            "cli",
            dsh.clone(),
            ["field=cli;", "category=cli_unavailable"],
        ),
        (
            "isolation",
            agy,
            ["field=isolation;", "category=isolation_unavailable"],
        ),
        (
            "sign_in",
            mcode(),
            ["field=sign_in;", "category=credential"],
        ),
        (
            "profile",
            dsh.clone(),
            ["field=headless_profile;", "reason=profile_unreadable"],
        ),
        (
            "unlisted",
            spec(Vendor::Dsh, "deepseek-unlisted", None),
            [
                "field=model; allowed=deepseek-listed;",
                "reason=model_not_listed",
            ],
        ),
        (
            "home",
            dsh,
            ["field=isolated_home;", "category=configuration"],
        ),
    ] {
        let f = Fixture::new().await;
        f.ready_for_acp();
        let state = f.dir.path();
        // A lost sign-in or isolation would refuse an mcode first seat as well.
        let first = if matches!(case, "sign_in" | "isolation") {
            claude()
        } else {
            mcode()
        };
        match case {
            "cli" => std::fs::remove_file(state.join("fake-dsh")).unwrap(),
            "isolation" => set_one_shot_isolation_for_tests(state, None),
            "sign_in" => {
                let home = polyclave_adapters::mcode_reviewer_data_dir(state).unwrap();
                std::fs::remove_file(home.join("auth.json")).unwrap();
            }
            "profile" => {
                let patch = state.join("canary.patch.yml");
                std::fs::write(&patch, [0xff, 0xfe]).unwrap();
                set_dsh_user_patch_for_tests(state, Some(patch));
            }
            "unlisted" => {
                std::fs::remove_file(state.join("fake-dsh")).unwrap();
                add_deepseek_profile(&f.hub.store);
            }
            "home" => std::fs::write(state.join("hub-homes"), "").unwrap(),
            _ => unreachable!(),
        }
        f.store_policy(
            ReviewMode::TokenSaverBlind,
            &[first, seat],
            ScmPolicy::SingleAccount,
        );
        let gate = f.run_gate(json!({})).await;
        f.assert_refused(&gate, &needles);
        f.assert_refused(&gate, &["seat_index=1", "remote_capability=not_checked"]);
        f.hub.close().await;
    }
}

fn add_deepseek_profile(store: &Store) {
    store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                 VALUES('deepseek-api','DeepSeek','openai_compat','https://api.deepseek.com/v1','fixture','[\"deepseek-listed\"]','now');",
            )?;
            Ok(())
        })
        .unwrap();
}

/// The contract itself, which the version before S25-14 does not have.
mod contract {
    use super::*;
    use polyclave_hub::pr_gate::{preflight_reviewer_seats, preflight_saved_seats};

    fn host(f: &Fixture, clis: &[Vendor]) -> HostReviewerExecutor {
        let missing = f.dir.path().join("missing");
        let all = [
            (Vendor::Claude, "fake-claude"),
            (Vendor::Dsh, "fake-dsh"),
            (Vendor::Agy, "fake-agy"),
            (Vendor::Mcode, "fake-mcode"),
            (Vendor::Codex, "fake-claude"),
        ];
        HostReviewerExecutor {
            store: f.hub.store.clone(),
            state: f.dir.path().to_path_buf(),
            cli_overrides: all
                .into_iter()
                .map(|(vendor, name)| {
                    let found = clis.contains(&vendor);
                    let path = if found {
                        f.dir.path().join(name)
                    } else {
                        missing.clone()
                    };
                    (vendor, path)
                })
                .collect(),
        }
    }

    async fn assert_passes_unverified(seats: &[ReviewerSpec]) {
        let f = Fixture::new().await;
        add_deepseek_profile(&f.hub.store);
        f.ready_for_acp();
        let all = [
            Vendor::Claude,
            Vendor::Codex,
            Vendor::Dsh,
            Vendor::Agy,
            Vendor::Mcode,
        ];
        let host = host(&f, &all);
        for seat in seats {
            let passed = host.preflight_reviewer(seat).unwrap();
            assert_eq!(passed.remote_capability, RemoteCapability::NotChecked);
            host.preflight_combination(seat).unwrap();
        }
        assert!(f.started().is_empty());
        f.hub.close().await;
    }

    #[tokio::test]
    async fn passing_seats_without_a_hub_home_never_claim_a_checked_remote() {
        assert_passes_unverified(&[
            // Served by the API profile, without looking at its credential.
            spec(Vendor::Dsh, "deepseek-listed", None),
            // Nobody asked a vendor whether this model exists.
            spec(Vendor::Mcode, "model-nobody-knows", HIGH),
        ])
        .await;
        // An executor without its own preflight keeps its availability check.
        let old = MockReviewer.preflight_reviewer(&claude()).unwrap();
        assert_eq!(old.remote_capability, RemoteCapability::Unknown);
    }

    #[tokio::test]
    async fn passing_seats_with_a_hub_home_never_claim_a_checked_remote() {
        assert_passes_unverified(&[
            claude(),
            spec(Vendor::Claude, "model-nobody-knows", None),
            spec(Vendor::Codex, "gpt-6.1-terra", HIGH),
            spec(Vendor::Dsh, DEEPSEEK, None),
            // Another DSH provider has its own effort levels.
            spec(Vendor::Dsh, "other/model", MEDIUM),
            spec(Vendor::Agy, "gemini-4-neon-medium", MEDIUM),
        ])
        .await;
    }

    #[tokio::test]
    async fn legal_combinations_pass_without_side_effects() {
        let f = Fixture::new().await;
        let host = host(&f, &[]);
        for seat in [
            claude(),
            spec(Vendor::Dsh, DEEPSEEK, HIGH),
            spec(Vendor::Dsh, "other/model", MEDIUM),
            spec(Vendor::Agy, "gemini-4-neon-medium", MEDIUM),
        ] {
            host.preflight_combination(&seat).unwrap();
        }
        assert!(!f.dir.path().join("hub-homes").exists());
        f.hub.close().await;
    }

    #[tokio::test]
    async fn every_failed_seat_is_reported_with_its_index_and_a_redacted_model() {
        let f = Fixture::new().await;
        f.ready_for_acp();
        let host = host(&f, &[Vendor::Mcode, Vendor::Dsh]);
        let secret = format!("sk{}", "-canary0123456789");
        let seats = [
            bad_dsh(),
            mcode(),
            spec(Vendor::Codex, &format!("/{}/canary/model", "Users"), None),
            spec(Vendor::Claude, "--canary-option", None),
            spec(Vendor::Codex, &secret, None),
        ];
        let failures = preflight_reviewer_seats(&host, &seats);
        let found: Vec<_> = failures
            .iter()
            .map(|x| (x.seat_index, x.field, x.model.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (0, "reasoning_effort", DEEPSEEK),
                (2, "cli", "[redacted]"),
                (3, "model", "--canary-option"),
                (4, "cli", "[redacted]"),
            ]
        );
        // A CLI that is missing today does not make a setting invalid.
        let saved = preflight_saved_seats(&host, &seats);
        let saved: Vec<_> = saved.iter().map(|x| x.seat_index).collect();
        assert_eq!(saved, [0, 3]);
        f.hub.close().await;
    }

    #[tokio::test]
    async fn dsh_profile_and_api_profile_failures_name_their_field() {
        let f = Fixture::new().await;
        let state = f.dir.path().to_path_buf();
        let host_dsh = host(&f, &[Vendor::Dsh]);
        let patch = state.join("canary.patch.yml");
        let model = |config: &str| format!("- id: agent-default-model\n  config: {config}\n");
        for (yaml, seat, field, reason) in [
            (
                model(
                    "{provider: deepseek-official, model: deepseek-flash, reasoningEffort: medium}",
                ),
                spec(Vendor::Dsh, DEEPSEEK, None),
                "reasoning_effort",
                "unsupported_profile_effort",
            ),
            (
                model("$env.CANARY"),
                spec(Vendor::Dsh, "default", HIGH),
                "headless_profile",
                "profile_model_unresolved",
            ),
        ] {
            std::fs::write(&patch, yaml).unwrap();
            set_dsh_user_patch_for_tests(&state, Some(patch.clone()));
            let failure = host_dsh.preflight_reviewer(&seat).unwrap_err();
            assert_eq!((failure.field, failure.reason_code), (field, reason));
            f.assert_private(&failure.to_string());
        }
        set_dsh_user_patch_for_tests(&state, None);

        // The profile lists the model, but its endpoint is unusable.
        f.hub
            .store
            .write(|db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                     VALUES('deepseek-bad','D','openai_compat','http://canary.example.invalid','fixture','[\"m\"]','now');",
                )?;
                Ok(())
            })
            .unwrap();
        let failure = host(&f, &[])
            .preflight_reviewer(&spec(Vendor::Dsh, "m", None))
            .unwrap_err();
        assert_eq!(
            (failure.field, failure.reason_code),
            ("api_profile", "api_profile_invalid")
        );
        f.assert_private(&failure.to_string());
        f.hub.close().await;
    }
}
