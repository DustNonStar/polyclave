//! Usage telemetry of one turn from synthetic vendor output, and its storage.

use polyclave_proto::Vendor;
use polyclave_store::{run_telemetry::*, Error, Store};
use serde_json::{json, Value};

const AT: i64 = 1_800_000_000_000;

fn observe(vendor: Vendor, resumed: bool, events: &[Value]) -> RunTelemetry {
    let mut observer = TelemetryObserver::new(vendor, TelemetryContext::default(), resumed);
    for event in events {
        observer.observe_line(&format!("{event}\n"), AT);
    }
    observer.snapshot(Some(1500))
}

fn tokens(value: u64) -> Measurement<u64> {
    Measurement::reported(Some(value))
}

fn step(id: Value, input: u64, output: u64) -> Value {
    json!({"type": "status", "status": "step_end", "stepId": id,
        "usage": {"input_tokens": input, "output_tokens": output}})
}

fn assert_unknown(telemetry: &RunTelemetry) {
    assert_eq!(telemetry.usage, TokenUsageTelemetry::default());
    assert_eq!(telemetry.usage_coverage, UsageCoverage::Unknown);
    assert!(telemetry.collection_error.is_some());
    let stored = serde_json::to_value(telemetry).unwrap();
    for field in [
        "input_tokens",
        "output_tokens",
        "cache_read_tokens",
        "cache_write_tokens",
        "reasoning_output_tokens",
        "cost_usd",
    ] {
        assert_eq!(
            stored["usage"][field],
            json!({"value": null, "source": "unknown"}),
            "{field}"
        );
    }
}

#[test]
fn codex_usage_is_kept_as_reported() {
    let telemetry = observe(
        Vendor::Codex,
        false,
        &[
            json!({"type": "thread.started", "thread_id": "t"}),
            json!({"type": "item.completed", "item": {"type": "agent_message", "text": "private words"}}),
            json!({"type": "turn.completed", "usage":
                {"input_tokens": 100, "cached_input_tokens": 80, "output_tokens": 0}}),
        ],
    );
    let usage = &telemetry.usage;
    // Codex counts the cached input in the input. Nothing is subtracted.
    assert_eq!(usage.input_tokens, tokens(100));
    assert_eq!(usage.input_includes_cache_read, Some(true));
    assert_eq!(usage.cache_read_tokens, tokens(80));
    // A reported zero is a value; what is not reported is not zero.
    assert_eq!(usage.output_tokens, tokens(0));
    assert_eq!(usage.cache_write_tokens, Measurement::default());
    assert_eq!(usage.reasoning_output_tokens, Measurement::default());
    assert_eq!(usage.cost_usd, Measurement::default());
    assert_eq!(telemetry.usage_coverage, UsageCoverage::Turn);
    assert_eq!(telemetry.collection_error, None);
    assert_eq!(telemetry.observed_at, Some(AT));

    // The time is the host's own measurement and says so.
    assert_eq!(
        serde_json::to_value(&telemetry).unwrap()["duration_ms"],
        json!({"value": 1500, "source": "host_observed"})
    );
    let text = serde_json::to_string(&telemetry).unwrap();
    assert!(!text.contains("private words"));
    assert_eq!(
        serde_json::from_str::<RunTelemetry>(&text).unwrap(),
        telemetry
    );
}

#[test]
fn a_total_that_may_cover_more_than_the_turn_is_marked() {
    let done = |input: u64| json!({"type": "turn.completed", "usage": {"input_tokens": input}});
    let repeated = observe(Vendor::Codex, false, &[done(10), done(10)]);
    assert_eq!(repeated.usage.input_tokens, tokens(10));
    assert_eq!(repeated.usage_coverage, UsageCoverage::Turn);
    let differing = observe(Vendor::Codex, false, &[done(10), done(15)]);
    assert_eq!(differing.usage.input_tokens, tokens(15));
    assert_eq!(differing.usage_coverage, UsageCoverage::Unknown);
    let resumed = observe(Vendor::Codex, true, &[done(10)]);
    assert_eq!(resumed.usage.input_tokens, tokens(10));
    assert_eq!(resumed.usage_coverage, UsageCoverage::Unknown);
}

#[test]
fn dsh_steps_are_added_once_and_a_final_total_replaces_them() {
    let end = json!({"type": "final", "reason": {"kind": "completed"}, "text": "private words"});
    let steps = [step(json!(1), 10, 1), step(json!(2), 20, 2)];
    let [one, two] = steps.clone();

    let running = observe(Vendor::Dsh, false, &steps);
    assert_eq!(running.usage.input_tokens, tokens(30));
    assert_eq!(running.usage_coverage, UsageCoverage::PartialTurn);

    // Repeated events count once. A step is an increment even after a resume.
    let ended = observe(
        Vendor::Dsh,
        true,
        &[one.clone(), one.clone(), two.clone(), one.clone(), end],
    );
    assert_eq!(ended.usage.input_tokens, tokens(30));
    assert_eq!(ended.usage.output_tokens, tokens(3));
    assert_eq!(ended.usage.cache_read_tokens, Measurement::default());
    assert_eq!(ended.usage.input_includes_cache_read, None);
    assert_eq!(ended.usage_coverage, UsageCoverage::Turn);

    for kind in ["final", "result", "turn.completed", "run.completed"] {
        let total = json!({"type": kind, "usage": {"input_tokens": 31, "output_tokens": 3}});
        let telemetry = observe(Vendor::Dsh, false, &[one.clone(), two.clone(), total]);
        assert_eq!(telemetry.usage.input_tokens, tokens(31), "{kind}");
        assert_eq!(telemetry.usage_coverage, UsageCoverage::Turn);
    }
}

#[test]
fn dsh_steps_that_do_not_add_up_stay_unknown() {
    let bare = json!({"type": "status", "status": "step_end", "stepId": 2});
    let nameless = json!({"type": "step_end", "usage": {"input_tokens": 4}});
    for events in [
        // One step did not report.
        vec![step(json!(1), 10, 1), bare],
        // Two steps, or one step twice?
        vec![nameless.clone(), nameless.clone()],
        vec![step(json!(1), 10, 1), nameless.clone()],
        // A retry, or a correction of the same step?
        vec![step(json!("a"), 10, 1), step(json!("a"), 12, 1)],
        vec![json!({"type": "final", "reason": {"kind": "completed"}})],
        vec![],
    ] {
        assert_unknown(&observe(Vendor::Dsh, false, &events));
    }
    let single = observe(Vendor::Dsh, false, &[nameless]);
    assert_eq!(single.usage.input_tokens, tokens(4));
}

#[test]
fn agy_usage_is_read_only_where_it_is_explicit() {
    let bridge = [
        json!({"event": "init", "conversation_id": "c"}),
        json!({"event": "text", "text": "private words"}),
        json!({"event": "result", "result": {"status": "SUCCESS", "denied_tools": []}}),
    ];
    assert_unknown(&observe(Vendor::Agy, false, &bridge));
    let usage = json!({"input_tokens": 5, "output_tokens": 6, "cost_usd": 0.5});
    for event in [
        json!({"event": "result", "result": {"status": "SUCCESS", "usage": usage}}),
        json!({"type": "result", "usage": usage}),
    ] {
        let telemetry = observe(Vendor::Agy, false, &[event]);
        assert_eq!(telemetry.usage.input_tokens, tokens(5));
        assert_eq!(telemetry.usage.output_tokens, tokens(6));
        assert_eq!(
            telemetry.usage.cost_usd,
            Measurement::reported(Some(0.5_f64))
        );
        assert_eq!(telemetry.usage.input_includes_cache_read, None);
    }
}

#[test]
fn claude_lines_give_what_the_whole_output_gives() {
    let events = [
        json!({"type": "system", "subtype": "init", "model": "claude-init", "claude_code_version": "2.1.357"}),
        json!({"type": "assistant", "message": {"model": "claude-opus-5-6"}}),
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed",
            "rateLimitType": "five_hour", "utilization": 0.5, "resetsAt": 1_800_003_600}}),
        json!({"type": "result", "total_cost_usd": 0.25, "usage": {"input_tokens": 12, "output_tokens": 34}}),
    ];
    let context = TelemetryContext {
        collected_at: AT,
        ..Default::default()
    };
    let output: String = events.iter().map(|e| format!("{e}\n")).collect();
    let whole = parse_claude_sdk_cli_telemetry(&output, &context).unwrap();
    let mut lines = observe(Vendor::Claude, true, &events);
    assert_eq!(lines.usage_coverage, UsageCoverage::Turn);
    assert_eq!(lines.usage.input_includes_cache_read, Some(false));
    lines.duration_ms = whole.duration_ms;
    lines.observed_at = whole.observed_at;
    assert_eq!(lines, whole);

    // Stopped before the result: the model and the quota, but no usage.
    let stopped = observe(Vendor::Claude, false, &events[..3]);
    assert_unknown(&stopped);
    assert!(stopped.invocation.effective_model.is_some());
    assert!(stopped.quota.post_run.is_some());
}

#[test]
fn broken_values_and_private_text_never_get_in() {
    let hostile = [
        json!({"type": "turn.completed", "model": "someone@example.com", "text": "private words",
            "usage": {"input_tokens": -1, "output_tokens": "7", "cached_input_tokens": 1.5, "note": "private words"}}),
        json!({"type": "result", "model": "sk-ant-secret", "total_cost_usd": -1.0,
            "usage": {"input_tokens": -1, "output_tokens": "7"}}),
        json!(["type"]),
        json!({"type": {"type": "result"}, "usage": []}),
        json!({"type": "result", "result": "private words", "usage": "private words"}),
        json!(null),
    ];
    for vendor in [
        Vendor::Codex,
        Vendor::Claude,
        Vendor::Dsh,
        Vendor::Agy,
        Vendor::Mcode,
    ] {
        let mut observer = TelemetryObserver::new(vendor, TelemetryContext::default(), false);
        for event in &hostile {
            observer.observe_line(&event.to_string(), AT);
            observer.observe_line(&event.to_string()[1..], AT);
        }
        for line in ["", "private words", "{\"type\":\"resu", "\u{0}"] {
            observer.observe_line(line, AT);
        }
        let telemetry = observer.snapshot(None);
        assert_unknown(&telemetry);
        assert_eq!(telemetry.duration_ms, Measurement::default());
        let text = serde_json::to_string(&telemetry).unwrap();
        for private in ["private words", "example.com", "sk-ant"] {
            assert!(!text.contains(private), "{vendor:?}: {text}");
        }
    }
}

#[test]
fn invented_quota_windows_cannot_grow_a_row() {
    let events: Vec<_> = (0..500)
        .map(|n| {
            json!({"type": "rate_limit_event", "rate_limit_info":
                {"rateLimitType": format!("window-{n}"), "utilization": 0.5}})
        })
        .collect();
    let quota = observe(Vendor::Claude, false, &events)
        .quota
        .post_run
        .unwrap();
    assert_eq!(quota.additional_windows.len(), 32);
}

/// A Run `r` with two attempts. Turns 1 and 2 ran in attempts 1 and 2, and
/// turn 3 never got a process.
fn ledger() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    let (hub, _) = store.project_hub("/a", "a").unwrap();
    store
        .write(move |db| {
            db.execute_batch(&format!(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('w','w','worker','/a','builtin-hub','default','now');
                 INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t','{hub}','/a','t','{{}}','explicit_user','active','now','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES('r','t','{hub}','w','q','/a','codex','i','m','main','b','done','now','now');
                 INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at) VALUES(1,'r',1,'b1','/w1','completed','now'),(2,'r',2,'b2','/w2','completed','now');"
            ))?;
            for (turn, attempt, end) in [(1, 1, "exit"), (2, 2, "exit"), (3, 2, "never_started")] {
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,started_at)
                     VALUES(?1,'w','r',?2,'start','completed','authorized','h','b','tok-'||?1,?3,'now')",
                    rusqlite::params![turn, attempt, end],
                )?;
            }
            Ok(())
        })
        .unwrap();
    (dir, store)
}

fn done(input: u64) -> RunTelemetry {
    observe(
        Vendor::Codex,
        false,
        &[json!({"type": "turn.completed", "usage": {"input_tokens": input, "output_tokens": 1}})],
    )
}

/// In `ledger`, turn N belongs to attempt N.
fn record(store: &Store, turn: u32, telemetry: &RunTelemetry) {
    store
        .record_run_usage_telemetry("r", turn, turn.into(), Vendor::Codex, telemetry)
        .unwrap();
}

#[test]
fn recording_a_turn_again_replaces_its_row() {
    let (_dir, store) = ledger();
    for _ in 0..3 {
        record(&store, 1, &done(10));
    }
    let first = store.run_usage_telemetry("r").unwrap();
    assert_eq!(first.turns.len(), 1);
    assert_eq!(first.turns[0].telemetry, done(10));
    // Turn 2 had a process but has no record. Turn 3 never started.
    assert_eq!(first.total.missing_turns, 1);
    assert!(!first.total.complete);
    assert_eq!(first.total.usage, TokenUsageTelemetry::default());
    assert_eq!(first.total.duration_ms, Measurement::default());

    record(&store, 2, &done(5));
    record(&store, 1, &done(10));
    let both = store.run_usage_telemetry("r").unwrap();
    assert_eq!(both.turns.len(), 2);
    assert_eq!(
        (both.total.recorded_turns, both.total.missing_turns),
        (2, 0)
    );
    assert!(both.total.complete);
    assert_eq!(both.total.usage.input_tokens, tokens(15));
    assert_eq!(both.total.usage.output_tokens, tokens(2));
    assert_eq!(both.total.usage.input_includes_cache_read, Some(true));
    // Nobody reported these, so the sum is not zero.
    assert_eq!(both.total.usage.cache_read_tokens, Measurement::default());
    assert_eq!(both.total.usage.cost_usd, Measurement::default());
    assert_eq!(both.total.duration_ms, Measurement::observed(Some(3000)));

    // A corrected snapshot replaces the old one.
    record(&store, 2, &done(6));
    let corrected = store.run_usage_telemetry("r").unwrap();
    assert_eq!(corrected.total.usage.input_tokens, tokens(16));
}

#[test]
fn one_turn_without_usage_makes_the_total_unknown() {
    let (_dir, store) = ledger();
    let silent = observe(Vendor::Codex, false, &[]);
    let resumed = observe(
        Vendor::Codex,
        true,
        &[json!({"type": "turn.completed", "usage": {"input_tokens": 9}})],
    );
    for second in [silent, resumed] {
        record(&store, 1, &done(10));
        record(&store, 2, &second);
        let usage = store.run_usage_telemetry("r").unwrap();
        assert!(!usage.total.complete);
        assert_eq!(usage.total.usage, TokenUsageTelemetry::default());
        // The host timed both turns itself.
        assert_eq!(usage.total.duration_ms, Measurement::observed(Some(3000)));
        assert_eq!(usage.turns[0].telemetry.usage.input_tokens, tokens(10));
    }
}

#[test]
fn only_the_turn_of_that_run_and_attempt_is_stored() {
    let (_dir, store) = ledger();
    for (run, attempt, turn, vendor) in [
        ("other", 1, 1, Vendor::Codex),
        ("r", 2, 1, Vendor::Codex),
        ("r", 1, 99, Vendor::Codex),
        ("r", 1, 1, Vendor::Claude),
    ] {
        assert!(matches!(
            store.record_run_usage_telemetry(run, attempt, turn, vendor, &done(1)),
            Err(Error::NotFound)
        ));
    }
    let empty = store.run_usage_telemetry("other").unwrap();
    assert_eq!(empty, RunUsage::default());
    assert!(!empty.total.complete);
}

#[test]
fn a_row_that_cannot_be_read_is_missing_and_hides_no_other() {
    let (_dir, store) = ledger();
    record(&store, 1, &done(1));
    record(&store, 2, &done(1));
    store
        .write(|db| {
            db.execute(
                "UPDATE run_usage_telemetry SET telemetry_json='{' WHERE turn_id=2",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let usage = store.run_usage_telemetry("r").unwrap();
    assert_eq!(usage.turns.len(), 1);
    assert_eq!(usage.total.missing_turns, 1);
    assert_eq!(usage.total.usage, TokenUsageTelemetry::default());
}

#[test]
fn an_older_ledger_gets_the_table_once_and_keeps_its_rows() {
    let (dir, store) = ledger();
    let path = dir.path().join("db.sqlite");
    let version = |store: &Store| -> i64 {
        store
            .read(|db| Ok(db.pragma_query_value(None, "user_version", |r| r.get(0))?))
            .unwrap()
    };
    let before = version(&store);
    store
        .write(|db| Ok(db.execute_batch("DROP TABLE run_usage_telemetry;")?))
        .unwrap();
    drop(store);

    let store = Store::open(&path).unwrap();
    let upgraded = store.run_usage_telemetry("r").unwrap();
    assert_eq!(upgraded.total.missing_turns, 2);
    record(&store, 1, &done(10));
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.run_usage_telemetry("r").unwrap().turns.len(), 1);
    assert_eq!(version(&store), before);
}
