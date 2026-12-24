//! Run usage and quota telemetry, from synthetic Claude Code output.

use polyclave_hub::run_telemetry::*;
use serde_json::{json, Value};

const COLLECTED: i64 = 1_800_000_000_000;

fn name(text: &str) -> Option<Label> {
    Some(Label::new(text).expect("a plain identifier"))
}

fn context() -> TelemetryContext {
    TelemetryContext {
        run_id: name("r1"),
        attempt_no: Some(2),
        requested_model: name("opus"),
        requested_reasoning_effort: name("high"),
        requested_fast_mode: Some(true),
        surface: InvocationSurface::SdkCli,
        pre_run_quota: None,
        collected_at: COLLECTED,
        concurrent_run_ids: Some(vec![]),
    }
}

fn stream(events: &[Value]) -> String {
    events.iter().map(|e| format!("{e}\n")).collect()
}

fn init() -> Value {
    json!({"type": "system", "subtype": "init", "session_id": "s", "model": "claude-init",
        "claude_code_version": "2.1.357", "fast_mode_state": "on"})
}

fn assistant(model: &str, parent: Option<&str>) -> Value {
    json!({"type": "assistant", "parent_tool_use_id": parent,
        "message": {"model": model, "content": [{"type": "text", "text": "private words"}]}})
}

fn result() -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "result": "private words",
        "total_cost_usd": 0.25, "fast_mode_state": "cooldown",
        "usage": {"input_tokens": 12, "output_tokens": 34, "cache_read_input_tokens": 0,
            "cache_creation_input_tokens": 56,
            "cache_creation": {"ephemeral_5m_input_tokens": 0, "ephemeral_1h_input_tokens": 56}},
        "modelUsage": {"claude-opus-5-6": {"inputTokens": 100, "outputTokens": 200,
            "cacheReadInputTokens": 300, "cacheCreationInputTokens": 400}}})
}

fn limit(window: &str, status: &str, used: f64, overage: bool) -> Value {
    json!({"type": "rate_limit_event", "rate_limit_info": {"status": status,
        "rateLimitType": window, "utilization": used, "resetsAt": 1_800_003_600,
        "isUsingOverage": overage}})
}

fn parse(output: &str) -> RunTelemetry {
    parse_claude_sdk_cli_telemetry(output, &context()).expect("Claude output")
}

fn round_trip(telemetry: &RunTelemetry) {
    let json = serde_json::to_string(telemetry).unwrap();
    assert_eq!(
        &serde_json::from_str::<RunTelemetry>(&json).unwrap(),
        telemetry
    );
}

#[test]
fn a_full_stream_gives_every_reported_value() {
    let telemetry = parse(&stream(&[
        init(),
        assistant("claude-opus-5-6", None),
        assistant("claude-haiku-5-5", Some("tool-1")),
        assistant("<synthetic>", None),
        limit("five_hour", "allowed", 0.5, false),
        limit("seven_day", "allowed_warning", 0.75, false),
        limit("seven_day_opus", "allowed", 0.25, false),
        result(),
    ]));
    let i = &telemetry.invocation;
    assert_eq!(i.provider, name("claude"));
    assert_eq!(i.requested_model, name("opus"));
    assert_eq!(i.effective_model, name("claude-opus-5-6"));
    assert_eq!(i.requested_reasoning_effort, name("high"));
    // Claude Code does not report the effort, and the request is not proof.
    assert_eq!(i.effective_reasoning_effort, None);
    assert_eq!(i.requested_fast_mode, Some(true));
    assert_eq!(i.effective_fast_mode, Some(false));
    assert_eq!(i.agent_client_name, name("claude-code"));
    assert_eq!(i.agent_client_version, name("2.1.357"));
    assert_eq!(i.invocation_surface, InvocationSurface::SdkCli);

    let u = &telemetry.usage;
    assert_eq!(u.input_tokens, Measurement::reported(Some(12)));
    assert_eq!(u.output_tokens, Measurement::reported(Some(34)));
    // A reported zero is a value.
    assert_eq!(u.cache_read_tokens, Measurement::reported(Some(0)));
    assert_eq!(u.cache_write_tokens, Measurement::reported(Some(56)));
    assert_eq!(u.cache_ttl_label, name("1h"));
    // Exactly the vendor's figure: no multiplier.
    assert_eq!(u.cost_usd, Measurement::reported(Some(0.25)));

    let q = telemetry.quota.post_run.as_ref().unwrap();
    assert_eq!(telemetry.quota.pre_run, None);
    assert_eq!(q.five_hour_utilization_pct, Some(50.0));
    assert_eq!(q.weekly_utilization_pct, Some(75.0));
    assert_eq!(q.five_hour_reset_at, Some(1_800_003_600_000));
    assert_eq!(q.additional_windows.len(), 1);
    assert_eq!(q.additional_windows[0].label.as_str(), "seven_day_opus");
    assert_eq!(q.collected_at, COLLECTED);
    assert_eq!(q.source, MeasurementSource::VendorReported);
    assert_eq!(q.freshness_secs, None);
    assert_eq!(q.rate_limited, Some(false));
    assert_eq!(q.extra_billing_triggered, Some(false));

    assert_eq!(telemetry.collection_error, None);
    assert!(!serde_json::to_string(&telemetry)
        .unwrap()
        .contains("private words"));
    round_trip(&telemetry);
}

#[test]
fn json_output_parses_as_one_object_an_array_or_pretty_text() {
    let single = parse(&result().to_string());
    assert_eq!(single.invocation.effective_model, name("claude-opus-5-6"));
    assert_eq!(single.usage.input_tokens.value(), Some(12));
    assert_eq!(single.invocation.agent_client_version, None);
    assert_eq!(
        parse(&serde_json::to_string_pretty(&result()).unwrap()),
        single
    );
    let array = parse(&json!([init(), result()]).to_string());
    assert_eq!(array.invocation.agent_client_version, name("2.1.357"));
    assert_eq!(array.usage, single.usage);
}

#[test]
fn unreported_values_stay_unknown_and_never_become_zero() {
    let bare = json!({"type": "result", "subtype": "success",
        "usage": {"input_tokens": -3, "output_tokens": "7"}, "total_cost_usd": -1.0});
    for output in [stream(&[init()]), stream(&[init(), bare])] {
        let telemetry = parse(&output);
        assert_eq!(telemetry.usage, TokenUsageTelemetry::default());
        assert_eq!(
            telemetry.usage.input_tokens.source(),
            MeasurementSource::Unknown
        );
        assert_eq!(telemetry.quota.post_run, None);
        let json = serde_json::to_value(&telemetry).unwrap();
        for field in ["input_tokens", "cache_read_tokens", "cost_usd"] {
            assert_eq!(
                json["usage"][field],
                json!({"value": null, "source": "unknown"})
            );
        }
        round_trip(&telemetry);
    }
    // A stored value without a source, or the reverse, is refused.
    for bad in [
        json!({"value": 0, "source": "unknown"}),
        json!({"value": null, "source": "vendor_reported"}),
    ] {
        assert!(serde_json::from_value::<Measurement<u64>>(bad).is_err());
    }
    let estimate = Measurement::estimated(Some(5_u64));
    assert_eq!(estimate.source(), MeasurementSource::Estimated);
    assert_eq!(Measurement::<u64>::estimated(None), Measurement::default());
}

#[test]
fn several_results_use_the_running_total_or_stay_unknown() {
    let twice = parse(&stream(&[init(), result(), result()]));
    assert_eq!(twice.usage.input_tokens.value(), Some(100));
    assert_eq!(twice.usage.cache_write_tokens.value(), Some(400));
    let mut no_total = result();
    no_total["modelUsage"] = Value::Null;
    let unknown = parse(&stream(&[result(), no_total]));
    assert_eq!(unknown.usage.input_tokens.value(), None);
}

#[test]
fn a_limit_hit_or_extra_billing_during_the_run_is_kept() {
    let telemetry = parse(&stream(&[
        limit("five_hour", "rejected", 1.0, false),
        limit("five_hour", "allowed", 0.01, true),
        limit("five_hour", "allowed", 42.0, false),
    ]));
    let q = telemetry.quota.post_run.unwrap();
    assert_eq!(q.rate_limited, Some(true));
    assert_eq!(q.extra_billing_triggered, Some(true));
    // 42 is no fraction, so the unit is not known.
    assert_eq!(q.five_hour_utilization_pct, None);
}

#[test]
fn quota_usage_is_read_in_percent() {
    let usage = json!({
        "five_hour": {"utilization": 42.5, "resets_at": "2027-01-15T10:00:00.123+02:00"},
        "seven_day": {"utilization": 3, "resets_at": "2028-02-29T00:00:00Z"},
        "seven_day_opus": null,
        "seven_day_sonnet": {"utilization": 0.0, "resets_at": "soon"},
        "account_email": "someone@example.com",
    });
    let q = parse_claude_quota_usage(&usage, COLLECTED, Some(4), Some(&[])).unwrap();
    assert_eq!(q.five_hour_utilization_pct, Some(42.5));
    assert_eq!(q.five_hour_reset_at, Some(1_800_000_000_000));
    assert_eq!(q.weekly_utilization_pct, Some(3.0));
    assert_eq!(q.weekly_reset_at, Some(1_835_395_200_000));
    assert_eq!(q.additional_windows.len(), 1);
    assert_eq!(q.additional_windows[0].reset_at, None);
    assert_eq!(q.freshness_secs, Some(4));
    assert_eq!(q.rate_limited, None);
    assert!(!serde_json::to_string(&q).unwrap().contains("someone"));
    for empty in [json!({}), json!([]), json!({"five_hour": {}})] {
        assert_eq!(
            parse_claude_quota_usage(&empty, COLLECTED, None, None),
            None
        );
    }
}

#[test]
fn a_shared_account_change_is_not_attributed_to_one_run() {
    let snapshot = |used: f64, reset: i64, others: Option<&[String]>| {
        let mut s = SubscriptionQuotaSnapshot::new(COLLECTED, others);
        s.five_hour_utilization_pct = Some(used);
        s.five_hour_reset_at = Some(reset);
        Some(s)
    };
    let change = |pre_run, post_run| {
        QuotaTelemetry { pre_run, post_run }
            .change_without_concurrent_runs()
            .map(|c| c.five_hour_pct)
    };
    let other = ["r2".to_owned()];
    let alone: Option<&[String]> = Some(&[]);
    assert_eq!(
        change(snapshot(10.0, 1, alone), snapshot(15.0, 1, alone)),
        Some(Some(5.0))
    );
    // The window reset in between.
    assert_eq!(
        change(snapshot(90.0, 1, alone), snapshot(5.0, 2, alone)),
        Some(None)
    );
    // Another Run was active, nobody checked, or one ID could not be kept.
    let odd = ["not an id".to_owned()];
    for others in [Some(&other[..]), None, Some(&odd[..])] {
        assert_eq!(
            change(snapshot(10.0, 1, alone), snapshot(15.0, 1, others)),
            None
        );
    }
    assert_eq!(change(None, snapshot(15.0, 1, alone)), None);
    let kept = snapshot(1.0, 1, Some(&other)).unwrap();
    assert_eq!(kept.concurrent_active_run_ids, other);
}

#[test]
fn credentials_and_emails_are_never_labels() {
    for bad in [
        "",
        "someone@example.com",
        "sk-ant-abc",
        "Bearer abc",
        "ghp_abc",
        "github_token",
        "proxy/sk-ant-abc",
        "eyJhbGciOi",
        "arn:aws:bedrock:us-east-1:1:model/x",
        "line\nbreak",
        &"a".repeat(129),
    ] {
        assert_eq!(Label::new(bad), None, "{bad}");
        assert!(serde_json::from_value::<Label>(json!(bad)).is_err());
    }
    for good in ["claude-opus-5-6[1m]", "claude-x@20260101", "openai/gpt-6.3"] {
        assert_eq!(Label::new(good).unwrap().as_str(), good);
    }
    let mut leaky = init();
    leaky["claude_code_version"] = json!("sk-ant-secret");
    leaky["model"] = json!("someone@example.com");
    let telemetry = parse(&stream(&[leaky]));
    assert_eq!(telemetry.invocation.agent_client_version, None);
    assert_eq!(telemetry.invocation.effective_model, None);
}

#[test]
fn collection_never_fails_the_run() {
    let broken = format!("not json\n{{\"type\": \"resu\n{}", result());
    let telemetry =
        collect_telemetry_fail_open(&context(), |c| parse_claude_sdk_cli_telemetry(&broken, c));
    assert_eq!(telemetry.usage.input_tokens.value(), Some(12));
    assert_eq!(telemetry.collection_error, None);

    let failed = |collect: fn(&TelemetryContext) -> Result<RunTelemetry, TelemetryError>| {
        let telemetry = collect_telemetry_fail_open(&context(), collect);
        // What was requested is still known; nothing else is claimed.
        assert_eq!(telemetry.run_id, name("r1"));
        assert_eq!(telemetry.invocation.requested_model, name("opus"));
        assert_eq!(telemetry.invocation.effective_model, None);
        assert_eq!(telemetry.usage, TokenUsageTelemetry::default());
        round_trip(&telemetry);
        telemetry.collection_error
    };
    for output in ["", "null", "[]", "{\"type\":\"turn.completed\"}", "plain"] {
        assert_eq!(
            parse_claude_sdk_cli_telemetry(output, &context()),
            Err(TelemetryError::NoClaudeEvent)
        );
    }
    assert_eq!(
        failed(|c| parse_claude_sdk_cli_telemetry("", c)),
        Some(TelemetryError::NoClaudeEvent)
    );
    assert_eq!(
        failed(|_| Err(TelemetryError::SourceUnavailable)),
        Some(TelemetryError::SourceUnavailable)
    );
    assert_eq!(
        failed(|_| panic!("collector bug")),
        Some(TelemetryError::CollectorPanicked)
    );
}

#[test]
fn the_structures_fit_other_providers() {
    for (provider, client, surface) in [
        ("codex", "codex-cli", InvocationSurface::Cli),
        ("antigravity", "agy", InvocationSurface::Agy),
        ("deepseek", "dsh", InvocationSurface::Api),
    ] {
        let telemetry = RunTelemetry {
            invocation: InvocationTelemetry {
                provider: name(provider),
                agent_client_name: name(client),
                invocation_surface: surface,
                ..Default::default()
            },
            usage: TokenUsageTelemetry {
                output_tokens: Measurement::estimated(Some(9)),
                ..Default::default()
            },
            ..Default::default()
        };
        round_trip(&telemetry);
    }
}

// ---------------------------------------------------------------------------
// From a real turn to `get_run`

#[cfg(unix)]
mod get_run {
    use super::*;
    use polyclave_core::{
        mirror::MirrorManager,
        runner::{RunnerConfig, TurnRunner},
        runs::{RunManager, RunRequest},
    };
    use polyclave_hub::repo_tools::RepoScope;
    use polyclave_proto::{TurnMode, Vendor};
    use polyclave_store::Store;
    use std::{
        ffi::OsString,
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
        process::Command,
        sync::Arc,
    };

    const ARGS: &str = "TELEMETRY_TEST_SUPERVISOR_ARGS";

    struct PassThroughIsolation;
    impl polyclave_adapters::WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), polyclave_adapters::Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    /// Not a test by itself: the supervisor process of the test below. This
    /// crate has no binary that could be it.
    #[test]
    fn supervisor_helper() {
        extern "C" {
            fn dup2(from: i32, to: i32) -> i32;
        }
        let Some(file) = std::env::var_os(ARGS) else {
            return;
        };
        let args = std::fs::read_to_string(file).unwrap();
        let args: Vec<OsString> = args.lines().skip(1).map(OsString::from).collect();
        // The launcher put the real stdout on 3 and this harness on /dev/null.
        println!();
        // SAFETY: both descriptors are open and nothing else uses them.
        assert_eq!(unsafe { dup2(3, 1) }, 1);
        std::process::exit(polyclave_os::supervisor_exec_entry(&args).unwrap_or(125));
    }

    fn script(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn get_run_returns_what_a_real_turn_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
        let (repo, state, home) = (root.join("repo"), root.join("state"), root.join("home"));
        for dir in [&repo, &state, &home] {
            std::fs::create_dir(dir).unwrap();
        }
        // An empty login. No other test of this binary reads these.
        polyclave_adapters::set_claude_keychain_disabled(true);
        std::env::set_var("CLAUDE_CONFIG_DIR", &home);
        std::env::remove_var("ANTHROPIC_API_KEY");
        std::env::remove_var("CLAUDE_CODE_OAUTH_TOKEN");
        for args in [
            &["init", "-b", "main", "--template="][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.invalid"],
            &["commit", "--allow-empty", "-m", "base"],
        ] {
            let git = Command::new("git").arg("-C").arg(&repo).args(args).output();
            assert!(git.unwrap().status.success(), "{args:?}");
        }
        let store = Store::open(state.join("test.sqlite")).unwrap();
        let (hub, _) = store.project_hub(&repo.to_string_lossy(), "repo").unwrap();
        let runs = RunManager::new(store, Arc::new(MirrorManager::new(&state).unwrap()));

        std::fs::write(
            root.join("events"),
            stream(&[
                init(),
                assistant("claude-opus-5-6", None),
                limit("five_hour", "allowed", 0.5, false),
                result(),
            ]),
        )
        .unwrap();
        // `init()` names a session that is no UUID, so nothing may resume it.
        script(
            &root.join("cli"),
            &format!(
                "#!/bin/sh\ncat >/dev/null\nexec sed 's/\"session_id\":\"s\",*//' '{}'\n",
                root.join("events").display()
            ),
        );
        script(
            &root.join("supervisor"),
            &format!(
                "#!/bin/sh\nexport {ARGS}=\"$0.$$\"\nprintf '%s\\n' \"$@\" >\"${ARGS}\"\nexec '{}' --exact get_run::supervisor_helper --nocapture 3>&1 >/dev/null\n",
                std::env::current_exe().unwrap().display()
            ),
        );
        let runner = TurnRunner::new(
            runs.clone(),
            &state,
            "telemetry".into(),
            RunnerConfig {
                supervisor: root.join("supervisor"),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: "unavailable".into(),
                claude: root.join("cli"),
                worker_isolation: Some(Arc::new(PassThroughIsolation)),
            },
            |_, _| {},
        )
        .unwrap();
        let request = RunRequest {
            hub_session_id: hub.clone(),
            request_id: "create".into(),
            vendor: Vendor::Claude,
            model: Some("opus".into()),
            reasoning_effort: None,
            repo_cwd: repo.clone(),
            instructions: "fixture".into(),
            base_branch: "main".into(),
            ticket_id: None,
            review_only: false,
        };
        let (run, _) = runs.accept(request).unwrap();
        let job = runner.schedule(&run.id, TurnMode::Start, "fixture".into());
        let run = job.unwrap().join().unwrap().unwrap();

        let scope = RepoScope::from_registered(&repo).unwrap();
        let view = scope.get_run(&runs, &hub, "hub", &run.id).unwrap();
        let view = serde_json::to_value(&view).unwrap();
        // The turn and the two corrections that ask for a missing result.
        let turns = view["usage"]["turns"].as_array().unwrap();
        assert_eq!(turns.len(), 3, "{view}");
        for turn in turns {
            let telemetry = &turn["telemetry"];
            let reported = |value: Value| json!({"value": value, "source": "vendor_reported"});
            assert_eq!(telemetry["usage"]["input_tokens"], reported(json!(12)));
            assert_eq!(telemetry["usage"]["cost_usd"], reported(json!(0.25)));
            assert_eq!(telemetry["duration_ms"]["source"], "host_observed");
            assert_eq!(
                telemetry["invocation"]["effective_model"],
                "claude-opus-5-6"
            );
            assert_eq!(
                telemetry["quota"]["post_run"]["five_hour_utilization_pct"],
                50.0
            );
        }
        let total = &view["usage"]["total"];
        assert_eq!(total["complete"], true);
        assert_eq!(total["usage"]["input_tokens"]["value"], 36);
        assert_eq!(
            total["usage"]["reasoning_output_tokens"],
            json!({"value": null, "source": "unknown"})
        );
        assert!(!view.to_string().contains("private words"));
    }
}
