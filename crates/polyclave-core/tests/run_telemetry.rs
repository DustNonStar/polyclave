//! Usage telemetry through the real `TurnRunner`: a supervised offline CLI
//! prints vendor events, and the store returns what the turn reported.
#![cfg(unix)]
mod common;

use common::repository;
use polyclave_core::{
    runner::{RunnerConfig, TurnRunner},
    runs::RunManager,
};
use polyclave_proto::{AgentEvent, RunDto, RunStatus, TurnMode, Vendor};
use polyclave_store::run_telemetry::*;
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::Duration,
};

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

/// Empty vendor homes, so that no test can reach a real login.
fn offline_homes() -> &'static Path {
    static HOMES: OnceLock<tempfile::TempDir> = OnceLock::new();
    HOMES
        .get_or_init(|| {
            polyclave_adapters::set_claude_keychain_disabled(true);
            let homes = tempfile::tempdir().unwrap();
            for (key, name) in [
                ("CLAUDE_CONFIG_DIR", "claude"),
                ("AGY_HOME", "agy"),
                ("CODEX_HOME", "codex"),
                ("DSH_HOME", "dsh"),
            ] {
                std::fs::create_dir(homes.path().join(name)).unwrap();
                std::env::set_var(key, homes.path().join(name));
            }
            for key in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"] {
                std::env::remove_var(key);
            }
            homes
        })
        .path()
}

struct Offline {
    _tmp: tempfile::TempDir,
    manager: RunManager,
    runner: TurnRunner,
    run_id: String,
    sessions: Mutex<mpsc::Receiver<()>>,
}

impl Offline {
    /// Every launch prints `lines` as they are and then runs `end`. `{TOKEN}`
    /// is the turn credential and `{ESCAPED}` the same in JSON escapes.
    fn new(vendor: Vendor, lines: &[String], end: &str) -> Self {
        let homes = offline_homes();
        let (tmp, manager, mut request) = repository();
        let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
        std::fs::write(root.join("lines"), lines.join("\n")).unwrap();
        // The credential is in the environment or in a host-written file.
        let script = |path: &Path, text: String| {
            std::fs::write(path, text).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        };
        script(
            &root.join("offline-vendor"),
            format!(
                r#"#!/usr/bin/env python3
import os, signal, sys
sys.stdin.read()
token = os.environ.get("POLYCLAVE_MCP_TOKEN", "")
escaped = "".join("\\u%04x" % ord(c) for c in token)
text = open({:?}, encoding="utf-8").read()
sys.stdout.write(text.replace("{{TOKEN}}", token).replace("{{ESCAPED}}", escaped))
sys.stdout.flush()
{end}
"#,
                root.join("lines")
            ),
        );
        // Real vendors start through a launcher that `exec`s another binary.
        let cli = root.join("cli");
        script(
            &cli,
            format!(
                "#!/bin/sh\nexec '{}' \"$@\"\n",
                root.join("offline-vendor").display()
            ),
        );
        // For agy the host's own executable is also the bridge that prints.
        let supervisor = root.join("supervisor");
        script(
            &supervisor,
            format!(
                "#!/bin/sh\n[ \"$1\" = --supervisor-exec ] && exec '{}' \"$@\"\nexec '{}' \"$@\"\n",
                env!("CARGO_BIN_EXE_polyclave-fake-agent"),
                cli.display()
            ),
        );
        let (session, sessions) = mpsc::channel();
        let runner = TurnRunner::new(
            manager.clone(),
            &root.join("state"),
            "telemetry".into(),
            RunnerConfig {
                supervisor,
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: cli.clone(),
                claude: cli.clone(),
                worker_isolation: Some(Arc::new(PassThroughIsolation)),
            },
            move |_, event| {
                if matches!(event, AgentEvent::Session { .. }) {
                    let _ = session.send(());
                }
            },
        )
        .unwrap()
        .with_agy(cli.clone())
        .with_dsh(cli)
        .with_codex_user_home(homes.join("codex"))
        .with_dsh_user_home(homes.join("dsh"));
        request.vendor = vendor;
        // dsh checks a model against the user's own configuration.
        request.model = (vendor != Vendor::Dsh).then(|| "fixture-model".into());
        let (run, _) = manager.accept(request).unwrap();
        Self {
            _tmp: tmp,
            manager,
            runner,
            run_id: run.id,
            sessions: Mutex::new(sessions),
        }
    }

    fn start(&self) -> std::thread::JoinHandle<Result<RunDto, polyclave_store::Error>> {
        self.runner
            .schedule(&self.run_id, TurnMode::Start, "fixture".into())
            .unwrap()
    }

    fn run(&self) -> RunDto {
        self.start().join().unwrap().unwrap()
    }

    fn usage(&self) -> RunUsage {
        self.manager
            .store
            .run_usage_telemetry(&self.run_id)
            .unwrap()
    }

    /// The stored text of every row, checked for the turn credentials.
    fn stored(&self) -> String {
        let (stored, tokens) = self
            .manager
            .store
            .read(|db| {
                let column = |sql: &str| -> polyclave_store::Result<Vec<String>> {
                    let mut query = db.prepare(sql)?;
                    let rows = query.query_map([], |r| r.get(0))?;
                    Ok(rows.collect::<rusqlite::Result<_>>()?)
                };
                Ok((
                    column("SELECT telemetry_json FROM run_usage_telemetry")?.join("\n"),
                    column("SELECT mcp_token FROM turns")?,
                ))
            })
            .unwrap();
        assert!(!tokens.is_empty());
        let read_back = serde_json::to_string(&self.usage()).unwrap();
        for private in tokens
            .iter()
            .map(String::as_str)
            .chain(["private words", "example.com"])
        {
            assert!(!stored.contains(private), "{stored}");
            assert!(!read_back.contains(private), "{read_back}");
        }
        stored
    }
}

fn lines(events: &[Value]) -> Vec<String> {
    events.iter().map(Value::to_string).collect()
}

fn tokens(value: u64) -> Measurement<u64> {
    Measurement::reported(Some(value))
}

fn assert_timed(telemetry: &RunTelemetry) {
    assert_eq!(
        telemetry.duration_ms.source(),
        MeasurementSource::HostObserved
    );
    assert!(telemetry.duration_ms.value().is_some());
}

fn codex_done() -> Value {
    json!({"type": "turn.completed", "usage":
        {"input_tokens": 100, "cached_input_tokens": 80, "output_tokens": 20}})
}

#[test]
fn claude_usage_cost_cache_model_and_quota_are_stored() {
    let offline = Offline::new(
        Vendor::Claude,
        &lines(&[
            json!({"type": "system", "subtype": "init", "model": "claude-init", "claude_code_version": "2.1.357"}),
            json!({"type": "assistant", "message": {"model": "claude-opus-5-6",
                "content": [{"type": "text", "text": "private words for someone@example.com"}]}}),
            json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed",
                "rateLimitType": "five_hour", "utilization": 0.5, "resetsAt": 1_800_003_600}}),
            json!({"type": "result", "subtype": "success", "result": "private words",
                "total_cost_usd": 0.25,
                "usage": {"input_tokens": 12, "output_tokens": 34, "cache_read_input_tokens": 0,
                    "cache_creation_input_tokens": 56,
                    "cache_creation": {"ephemeral_1h_input_tokens": 56}}}),
        ]),
        "",
    );
    // No result is submitted, so the host asks twice more: three turns.
    assert_eq!(offline.run().status, RunStatus::Failed);
    let usage = offline.usage();
    assert_eq!(usage.turns.len(), 3);
    for turn in &usage.turns {
        assert_eq!((turn.attempt_no, turn.vendor), (1, Vendor::Claude));
        let telemetry = &turn.telemetry;
        assert_eq!(telemetry.run_id, Label::new(&offline.run_id));
        let invocation = &telemetry.invocation;
        assert_eq!(invocation.requested_model, Label::new("fixture-model"));
        assert_eq!(invocation.effective_model, Label::new("claude-opus-5-6"));
        assert_eq!(invocation.requested_reasoning_effort, Label::new("medium"));
        assert_eq!(invocation.requested_fast_mode, None);
        assert_eq!(telemetry.usage.input_tokens, tokens(12));
        assert_eq!(telemetry.usage.output_tokens, tokens(34));
        assert_eq!(telemetry.usage.cache_read_tokens, tokens(0));
        assert_eq!(telemetry.usage.cache_write_tokens, tokens(56));
        assert_eq!(telemetry.usage.cache_ttl_label, Label::new("1h"));
        assert_eq!(
            telemetry.usage.cost_usd,
            Measurement::reported(Some(0.25_f64))
        );
        let quota = telemetry.quota.post_run.as_ref().unwrap();
        assert_eq!(quota.five_hour_utilization_pct, Some(50.0));
        // The host did not look for other Runs and does not claim there are none.
        assert!(!quota.concurrent_runs_known);
        assert_eq!(telemetry.collection_error, None);
        assert!(telemetry.observed_at.is_some());
        assert_timed(telemetry);
    }
    assert!(usage.total.complete);
    assert_eq!(usage.total.usage.input_tokens, tokens(36));
    assert_eq!(
        usage.total.usage.cost_usd,
        Measurement::reported(Some(0.75_f64))
    );
    offline.stored();
}

#[test]
fn codex_usage_of_failed_turns_is_stored_and_never_counted_twice() {
    let offline = Offline::new(
        Vendor::Codex,
        &lines(&[
            json!({"type": "item.completed", "item": {"type": "agent_message", "text": "private words {TOKEN}"}}),
            codex_done(),
            codex_done(),
        ]),
        "sys.exit(7)",
    );
    offline.run();
    let usage = offline.usage();
    assert_eq!(usage.turns.len(), 3);
    for turn in &usage.turns {
        assert_eq!(turn.telemetry.usage.input_tokens, tokens(100));
        assert_eq!(turn.telemetry.usage.cache_read_tokens, tokens(80));
        assert_eq!(turn.telemetry.usage.output_tokens, tokens(20));
        assert_eq!(turn.telemetry.usage.cost_usd, Measurement::default());
        assert_timed(&turn.telemetry);
    }
    assert_eq!(usage.total.usage.input_tokens, tokens(300));
    offline.stored();

    // The same turns once more, as after a replayed settlement.
    for turn in &usage.turns {
        offline
            .manager
            .store
            .record_run_usage_telemetry(
                &offline.run_id,
                turn.attempt_no,
                turn.turn_id,
                turn.vendor,
                &turn.telemetry,
            )
            .unwrap();
    }
    let replayed = offline.usage();
    assert_eq!(replayed.turns.len(), 3);
    assert_eq!(replayed.total, usage.total);
}

#[test]
fn a_resumed_codex_thread_has_no_provable_total() {
    let offline = Offline::new(
        Vendor::Codex,
        &lines(&[
            json!({"type": "thread.started", "thread_id": "fixture-thread"}),
            codex_done(),
        ]),
        "",
    );
    offline.run();
    let usage = offline.usage();
    let coverage: Vec<_> = usage
        .turns
        .iter()
        .map(|turn| turn.telemetry.usage_coverage)
        .collect();
    assert_eq!(
        coverage,
        [
            UsageCoverage::Turn,
            UsageCoverage::Unknown,
            UsageCoverage::Unknown
        ]
    );
    assert!(!usage.total.complete);
    assert_eq!(usage.total.usage.input_tokens, Measurement::default());
}

#[test]
fn dsh_and_agy_usage_is_stored_where_they_report_it() {
    let step = |id: u32, input: u64| json!({"type": "status", "status": "step_end", "stepId": id, "usage": {"input_tokens": input}});
    for (vendor, events) in [
        (
            Vendor::Dsh,
            vec![
                step(1, 10),
                step(1, 10),
                step(2, 20),
                json!({"type": "final", "reason": {"kind": "completed"}, "text": "private words"}),
            ],
        ),
        (
            Vendor::Agy,
            vec![
                json!({"event": "text", "text": "private words"}),
                json!({"event": "result", "result": {"status": "SUCCESS", "usage": {"input_tokens": 30}}}),
            ],
        ),
    ] {
        let offline = Offline::new(vendor, &lines(&events), "");
        let run = offline.run();
        let usage = offline.usage();
        assert_eq!(usage.turns.len(), 3, "{vendor:?}: {run:?}");
        for turn in &usage.turns {
            assert_eq!(turn.telemetry.usage.input_tokens, tokens(30));
            assert_eq!(turn.telemetry.usage.output_tokens, Measurement::default());
        }
        assert_eq!(usage.total.usage.input_tokens, tokens(90));
        assert_eq!(usage.total.usage.output_tokens, Measurement::default());
        offline.stored();
    }
}

#[test]
fn a_turn_without_usage_is_stored_as_unknown_and_not_as_zero() {
    let offline = Offline::new(
        Vendor::Codex,
        &lines(&[
            json!({"type": "item.completed", "item": {"type": "agent_message", "text": "private words"}}),
            json!({"type": "turn.completed"}),
        ]),
        "",
    );
    offline.run();
    let usage = offline.usage();
    assert_eq!(usage.turns.len(), 3);
    for turn in &usage.turns {
        assert_eq!(turn.telemetry.usage, TokenUsageTelemetry::default());
        assert_eq!(
            turn.telemetry.collection_error,
            Some(TelemetryError::UsageNotReported)
        );
        assert_timed(&turn.telemetry);
    }
    assert!(!usage.total.complete);
    let stored = offline.stored();
    let row: Value = serde_json::from_str(stored.lines().next().unwrap()).unwrap();
    for field in ["input_tokens", "output_tokens", "cost_usd"] {
        assert_eq!(
            row["usage"][field],
            json!({"value": null, "source": "unknown"})
        );
    }
}

#[test]
fn a_cancelled_turn_keeps_the_usage_it_had_reported() {
    let offline = Offline::new(
        Vendor::Codex,
        // The session event follows the usage, so the host has read both.
        &[
            lines(&[
                codex_done(),
                json!({"type": "thread.started", "thread_id": "fixture-thread"}),
            ]),
            vec![String::new()],
        ]
        .concat(),
        "signal.pause()",
    );
    let job = offline.start();
    offline
        .sessions
        .lock()
        .unwrap()
        .recv_timeout(Duration::from_secs(20))
        .unwrap();
    offline.runner.cancel(&offline.run_id).unwrap();
    let run = job.join().unwrap().unwrap();
    let expected = if polyclave_os::hard_stop_excludes_writers() {
        RunStatus::Interrupted
    } else {
        RunStatus::NeedsReview
    };
    assert_eq!(run.status, expected);
    let usage = offline.usage();
    assert_eq!(usage.turns.len(), 1);
    assert_eq!(usage.turns[0].telemetry.usage.input_tokens, tokens(100));
    assert_timed(&usage.turns[0].telemetry);
    offline.stored();
}

#[test]
fn broken_output_and_escaped_credentials_do_not_reach_the_ledger() {
    let offline = Offline::new(
        Vendor::Codex,
        &[
            "not json".into(),
            "{\"type\":\"turn.compl".into(),
            json!({"type": "item.completed", "item": {"text": "x".repeat(2 << 20)}}).to_string(),
            json!({"type": "turn.completed", "usage": {"input_tokens": -1, "output_tokens": "7"}})
                .to_string(),
            // JSON escapes hide the credential from a search of the raw line.
            "{\"type\":\"turn.completed\",\"model\":\"{ESCAPED}\",\"usage\":{\"input_tokens\":1}}"
                .into(),
            // Cut off without a line end.
            "{\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":".into(),
        ],
        "",
    );
    let run = offline.run();
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(
        run.detail.as_deref(),
        Some("no accepted result after 2 corrections")
    );
    let usage = offline.usage();
    assert_eq!(usage.turns.len(), 3);
    for turn in &usage.turns {
        assert_eq!(turn.telemetry.usage, TokenUsageTelemetry::default());
        assert_eq!(
            turn.telemetry.collection_error,
            Some(TelemetryError::SourceUnavailable)
        );
        assert_timed(&turn.telemetry);
    }
    offline.stored();
}

#[test]
fn a_failed_telemetry_write_changes_nothing_about_the_run() {
    let events = lines(&[codex_done()]);
    let stored = Offline::new(Vendor::Codex, &events, "").run();
    let offline = Offline::new(Vendor::Codex, &events, "");
    offline
        .manager
        .store
        .write(|db| {
            Ok(db.execute_batch(
                "CREATE TRIGGER reject_usage BEFORE INSERT ON run_usage_telemetry
                 BEGIN SELECT RAISE(ABORT, 'fixture write failure'); END;",
            )?)
        })
        .unwrap();
    let run = offline.run();
    assert_eq!(
        (run.status, run.detail, run.current_attempt),
        (stored.status, stored.detail, stored.current_attempt)
    );
    // The loss shows: three turns ran and none is recorded.
    let usage = offline.usage();
    assert!(usage.turns.is_empty());
    assert_eq!(usage.total.missing_turns, 3);
    assert!(!usage.total.complete);
    offline.manager.store.ensure_writable().unwrap();
}
