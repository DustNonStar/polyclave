//! Real-path acceptance tests for Worker turn stall watch (`stall-watch`).
//!
//! Exercises `TurnRunner` -> `spawn_supervised` with a `/bin/sh` wrapper that
//! `exec`s a differently named fake CLI (AGENTS.md delivery rule 2).

mod common;

#[cfg(unix)]
mod unix_acceptance {
    use super::common;
    use polyclave_core::{
        runner::{RunnerConfig, TurnRunner},
        stall::{
            StallWatchConfig, StuckCommandRecord, STALL_CPU_GROWTH_THRESHOLD,
            STUCK_COMMAND_EVENT_KIND,
        },
    };
    use polyclave_proto::TurnMode;
    use std::{
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
        sync::mpsc,
        time::Duration,
    };

    const TEST_STALL_LIMIT: Duration = Duration::from_millis(800);
    const TEST_POLL_INTERVAL: Duration = Duration::from_millis(50);
    const OUTER_TIMEOUT: Duration = Duration::from_secs(15);

    fn write_executable(path: &Path, content: &str) {
        std::fs::write(path, content).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    /// Creates a `/bin/sh` wrapper that `exec`s a differently named fake CLI,
    /// matching real vendor launchers (AGENTS.md delivery rule 2).
    fn create_wrapped_fake_cli(dir: &Path, real_cli_body: &str) -> PathBuf {
        let real_cli = dir.path_join_safe("opaque-vendor-runtime");
        write_executable(&real_cli, real_cli_body);
        let wrapper = dir.path_join_safe("codex-launcher.sh");
        write_executable(
            &wrapper,
            &format!("#!/bin/sh\nexec '{}' \"$@\"\n", real_cli.display()),
        );
        wrapper
    }

    trait PathJoinSafe {
        fn path_join_safe(&self, name: &str) -> PathBuf;
    }
    impl PathJoinSafe for Path {
        fn path_join_safe(&self, name: &str) -> PathBuf {
            self.join(name)
        }
    }

    fn run_with_timeout(
        runner: &TurnRunner,
        run_id: &str,
        timeout: Duration,
    ) -> polyclave_proto::RunDto {
        let handle = runner
            .schedule(run_id, TurnMode::Start, "run test".into())
            .unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(handle.join());
        });
        match rx.recv_timeout(timeout) {
            Ok(Ok(Ok(run))) => run,
            Ok(Ok(Err(err))) => panic!("turn failed: {err}"),
            Ok(Err(_)) => panic!("turn thread panicked"),
            Err(_) => {
                let _ = runner.cancel(run_id);
                let _ = runner.wait_idle(Duration::from_secs(5));
                panic!("turn hung past outer timeout ({timeout:?})");
            }
        }
    }

    fn stuck_command_events(store: &polyclave_store::Store) -> Vec<(i64, StuckCommandRecord)> {
        store
            .read(|db| {
                let mut stmt = db.prepare(
                    "SELECT turn_id, payload_json FROM events WHERE event_kind=?1 ORDER BY id ASC",
                )?;
                let rows = stmt
                    .query_map([STUCK_COMMAND_EVENT_KIND], |row| {
                        let turn_id: i64 = row.get(0)?;
                        let payload: String = row.get(1)?;
                        Ok((turn_id, payload))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .unwrap()
            .into_iter()
            .map(|(turn_id, payload)| {
                let rec: StuckCommandRecord = serde_json::from_str(&payload).unwrap();
                (turn_id, rec)
            })
            .collect()
    }

    fn attempt_worktree(store: &polyclave_store::Store, run_id: &str) -> PathBuf {
        let path: String = store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT worktree_path FROM attempts WHERE run_id=?1 ORDER BY id DESC LIMIT 1",
                    [run_id],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        PathBuf::from(path)
    }

    fn first_turn_status(
        store: &polyclave_store::Store,
        run_id: &str,
    ) -> (i64, String, Option<i32>, Option<String>) {
        store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT id, status, exit_code, end_reason FROM turns WHERE run_id=?1 ORDER BY id ASC LIMIT 1",
                    [run_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?)
            })
            .unwrap()
    }

    fn test_runner(
        manager: &polyclave_core::runs::RunManager,
        tmp_dir: &Path,
        codex: PathBuf,
        gate: PathBuf,
    ) -> TurnRunner {
        let user_codex = tmp_dir.join("user-codex");
        std::fs::create_dir_all(&user_codex).unwrap();
        TurnRunner::new(
            manager.clone(),
            &tmp_dir.join("state"),
            "stall-test".into(),
            RunnerConfig {
                supervisor: PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex,
                claude: "unavailable".into(),
                worker_isolation: None,
            },
            move |_, ev| {
                if matches!(ev, polyclave_proto::AgentEvent::Session { .. }) {
                    let _ = std::fs::write(&gate, b"go");
                }
            },
        )
        .unwrap()
        .with_codex_user_home(user_codex)
        .with_stall_config(StallWatchConfig {
            limit: TEST_STALL_LIMIT,
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: TEST_POLL_INTERVAL,
            auto_stop: true,
        })
    }

    #[test]
    fn stuck_child_is_ended_without_stopping_cli_and_recorded() {
        let (tmp, manager, request) = common::repository();
        let gate = tmp.path().join("baseline-gate");
        let fake_cli = create_wrapped_fake_cli(
            tmp.path(),
            &format!(
                r#"#!/bin/sh
if [ -f recovered-after-child-failure.txt ]; then
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
printf '{{"type":"thread.started","thread_id":"stall-pos-1"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
# Start a child command that sleeps at 0% CPU and holds stdout open.
/bin/sleep 60
rc=$?
if [ "$rc" -ne 0 ]; then
    printf 'child_rc=%s\n' "$rc" > recovered-after-child-failure.txt
    printf '{{"type":"item.completed","item":{{"type":"agent_message","text":"recovered"}}}}\n'
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
exit 1
"#,
                gate = gate.display()
            ),
        );
        let runner = test_runner(&manager, tmp.path(), fake_cli, gate);
        let (admitted, _) = manager.accept(request).unwrap();

        let run = run_with_timeout(&runner, &admitted.id, OUTER_TIMEOUT);

        let wt = attempt_worktree(&manager.store, &admitted.id);
        let marker = std::fs::read_to_string(wt.join("recovered-after-child-failure.txt"))
            .unwrap_or_else(|e| {
                panic!("CLI should have seen child failure and written recovery file: {e}; run={run:?}")
            });
        assert!(
            marker.starts_with("child_rc=") && marker.trim() != "child_rc=0",
            "expected non-zero child exit status, got {marker:?}"
        );

        let (turn1_id, status, exit_code, end_reason) =
            first_turn_status(&manager.store, &admitted.id);
        assert_eq!(status, "completed");
        assert_eq!(exit_code, Some(0));
        assert_eq!(end_reason.as_deref(), Some("exit"));

        let events = stuck_command_events(&manager.store);
        assert_eq!(events.len(), 1, "expected exactly 1 stuck_command event");
        let (event_turn_id, rec) = &events[0];
        assert_eq!(*event_turn_id, turn1_id);
        assert_eq!(rec.run_id, admitted.id);
        assert_eq!(rec.turn_id, turn1_id);
        assert!(rec.ended);
        assert!(rec.pid > 0);
        assert!(
            rec.command_line.contains("sleep") && rec.command_line.contains("60"),
            "record should name the child command, got: {}",
            rec.command_line
        );

        let hub_msgs = manager.store.hub_messages("hub").unwrap();
        let host_msgs: Vec<_> = hub_msgs.iter().filter(|m| m.source == "host").collect();
        assert_eq!(
            host_msgs.len(),
            1,
            "expected exactly 1 host message to lead Hub session, got: {host_msgs:?}"
        );
        assert!(host_msgs[0].text.contains(&admitted.id));
        assert!(host_msgs[0].text.contains("sleep"));
    }

    #[test]
    fn child_burning_cpu_is_not_touched_past_limit() {
        let (tmp, manager, request) = common::repository();
        let gate = tmp.path().join("baseline-gate");
        let fake_cli = create_wrapped_fake_cli(
            tmp.path(),
            &format!(
                r#"#!/bin/sh
if [ -f busy-finished-intact.txt ]; then
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
printf '{{"type":"thread.started","thread_id":"stall-neg-cpu"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
# Busy loop burning CPU for 1.6s (> 2x the 800ms stall limit).
python3 -c 'import time; end = time.monotonic() + 1.6
x = 0
while time.monotonic() < end:
    x = (x + 1) & 0xffff
'
rc=$?
if [ "$rc" -eq 0 ]; then
    printf 'ok\n' > busy-finished-intact.txt
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
exit "$rc"
"#,
                gate = gate.display()
            ),
        );
        let runner = test_runner(&manager, tmp.path(), fake_cli, gate);
        let (admitted, _) = manager.accept(request).unwrap();

        let _run = run_with_timeout(&runner, &admitted.id, OUTER_TIMEOUT);

        let wt = attempt_worktree(&manager.store, &admitted.id);
        assert!(
            wt.join("busy-finished-intact.txt").is_file(),
            "CPU-burning child should not have been terminated"
        );
        assert!(stuck_command_events(&manager.store).is_empty());
        assert!(manager
            .store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .all(|m| m.source != "host"));
    }

    #[test]
    fn cli_that_keeps_printing_is_not_touched_past_limit() {
        let (tmp, manager, request) = common::repository();
        let gate = tmp.path().join("baseline-gate");
        let fake_cli = create_wrapped_fake_cli(
            tmp.path(),
            &format!(
                r#"#!/bin/sh
if [ -f printing-kept-child-alive.txt ]; then
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
printf '{{"type":"thread.started","thread_id":"stall-neg-print"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
/bin/sleep 30 &
child_pid=$!
i=0
while [ "$i" -lt 9 ]; do
    /bin/sleep 0.2
    printf '{{"type":"item.completed","item":{{"type":"agent_message","text":"tick %s"}}}}\n' "$i"
    i=$((i + 1))
done
if kill -0 "$child_pid" 2>/dev/null; then
    kill "$child_pid" 2>/dev/null
    wait "$child_pid" 2>/dev/null
    printf 'alive\n' > printing-kept-child-alive.txt
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
exit 1
"#,
                gate = gate.display()
            ),
        );
        let runner = test_runner(&manager, tmp.path(), fake_cli, gate);
        let (admitted, _) = manager.accept(request).unwrap();

        let _run = run_with_timeout(&runner, &admitted.id, OUTER_TIMEOUT);

        let wt = attempt_worktree(&manager.store, &admitted.id);
        assert!(
            wt.join("printing-kept-child-alive.txt").is_file(),
            "sleeping child should not be touched while CLI keeps printing"
        );
        assert!(stuck_command_events(&manager.store).is_empty());
        assert!(manager
            .store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .all(|m| m.source != "host"));
    }

    #[test]
    fn turn_writing_files_is_not_touched_past_limit() {
        let (tmp, manager, request) = common::repository();
        let gate = tmp.path().join("baseline-gate");
        let fake_cli = create_wrapped_fake_cli(
            tmp.path(),
            &format!(
                r#"#!/bin/sh
if [ -f writing-kept-child-alive.txt ]; then
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
printf '{{"type":"thread.started","thread_id":"stall-neg-write"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
/bin/sleep 30 &
child_pid=$!
i=0
while [ "$i" -lt 9 ]; do
    /bin/sleep 0.2
    printf 'step %s\n' "$i" >> progress-file.txt
    i=$((i + 1))
done
if kill -0 "$child_pid" 2>/dev/null; then
    kill "$child_pid" 2>/dev/null
    wait "$child_pid" 2>/dev/null
    printf 'alive\n' > writing-kept-child-alive.txt
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
exit 1
"#,
                gate = gate.display()
            ),
        );
        let runner = test_runner(&manager, tmp.path(), fake_cli, gate);
        let (admitted, _) = manager.accept(request).unwrap();

        let _run = run_with_timeout(&runner, &admitted.id, OUTER_TIMEOUT);

        let wt = attempt_worktree(&manager.store, &admitted.id);
        assert!(
            wt.join("writing-kept-child-alive.txt").is_file(),
            "sleeping child should not be touched while worktree files are changing"
        );
        assert!(stuck_command_events(&manager.store).is_empty());
        assert!(manager
            .store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .all(|m| m.source != "host"));
    }

    /// Runs the real `spawn_supervised` + `/bin/sh` wrapper `exec`ing a
    /// differently named fake CLI + `OsStallProbe` + `StallWatcher` +
    /// `record_stuck_command` loop without `prepare_isolated_home_from`, so
    /// every real-OS case also executes in sandboxed Worker environments where
    /// isolated-home setup is restricted.
    fn run_supervised_stall_loop(
        wrapper: &Path,
        gate: &Path,
        work: &polyclave_core::runs::RunWork,
        state: &Path,
        store: &polyclave_store::Store,
        turn_id: i64,
    ) -> i32 {
        use polyclave_core::stall::{
            record_stuck_command, redact_command_line, OsStallProbe, StallWatcher,
        };
        use polyclave_os::{spawn_supervised, SpawnSpec, TURN_SCOPE_ENV};
        use std::{
            ffi::OsString,
            io::BufRead,
            sync::{
                atomic::{AtomicU64, Ordering},
                Arc,
            },
            time::Instant,
        };

        let worktree = &work.workspace.cwd;
        let repo = &work.id.run.repo;
        let run_id = work.run.id.as_str();

        let turn_scope = format!("test-stall-{}", uuid::Uuid::new_v4());
        let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        env.push((OsString::from(TURN_SCOPE_ENV), OsString::from(&turn_scope)));
        let released = state.join(format!("turn-{turn_id}.released"));
        let spec = SpawnSpec {
            supervisor: PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            worker: wrapper.to_path_buf(),
            args: Vec::new(),
            cwd: worktree.to_path_buf(),
            env,
            released,
        };
        let mut supervised = spawn_supervised(&spec).unwrap();
        let root_pid = supervised.identity().pid;
        supervised.go(b"go").unwrap();

        let probe = OsStallProbe::new(
            Some(turn_scope),
            Some(root_pid),
            worktree.to_path_buf(),
            repo.to_path_buf(),
        );
        let reader_scope = probe.scope();
        let gate_path = gate.to_path_buf();
        let output_seq = Arc::new(AtomicU64::new(0));
        let reader_seq = output_seq.clone();
        let mut stdout = supervised.take_stdout().unwrap();
        let reader = std::thread::spawn(move || {
            let mut line = String::new();
            let mut opened_gate = false;
            loop {
                line.clear();
                match stdout.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        reader_scope.capture_baseline();
                        if !opened_gate {
                            let _ = std::fs::write(&gate_path, b"go");
                            opened_gate = true;
                        }
                        reader_seq.fetch_add(1, Ordering::Release);
                    }
                }
            }
        });

        let mut watcher = StallWatcher::new(
            StallWatchConfig {
                limit: TEST_STALL_LIMIT,
                cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
                poll_interval: TEST_POLL_INTERVAL,
                auto_stop: true,
            },
            probe,
        );
        let mut seen = 0u64;
        let deadline = Instant::now() + OUTER_TIMEOUT;
        let code = loop {
            assert!(
                Instant::now() < deadline,
                "supervised turn hung past outer timeout ({OUTER_TIMEOUT:?})"
            );
            let cur = output_seq.load(Ordering::Acquire);
            if cur != seen {
                seen = cur;
                watcher.on_output(Instant::now());
            } else if let Some(action) = watcher.poll(Instant::now()) {
                let command_line =
                    redact_command_line(&action.target.command_line, worktree, state, &[]);
                let record = StuckCommandRecord {
                    run_id: run_id.to_owned(),
                    turn_id,
                    command_line,
                    pid: action.target.pid,
                    duration_stuck_secs: action.duration_stuck.as_secs(),
                    ended: action.ended,
                };
                record_stuck_command(store, "hub", &record).unwrap();
            }
            if let Some(code) = supervised.try_wait().unwrap() {
                break code;
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        let _ = reader.join();
        code
    }

    fn seed_turn_row(store: &polyclave_store::Store, run_id: &str) -> i64 {
        store
            .write({
                let run_id = run_id.to_owned();
                move |db| {
                    let (worker_session_id, attempt_id): (String, i64) = db.query_row(
                        "SELECT r.worker_session_id, a.id FROM runs r JOIN attempts a ON a.run_id=r.id WHERE r.id=?1 LIMIT 1",
                        [&run_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    db.execute(
                        "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                         VALUES(?1,?2,?3,'start','running','authorized','test','test','tok','now')",
                        rusqlite::params![worker_session_id, run_id, attempt_id],
                    )?;
                    Ok(db.last_insert_rowid())
                }
            })
            .unwrap()
    }

    #[test]
    fn supervised_real_path_ends_only_stuck_child_and_leaves_active_cases_alone() {
        // 1. Positive case: sleeping 0% CPU child holding output is ended; CLI sees failure,
        //    writes a file, finishes normally; record + lead message name the child.
        {
            let (tmp, manager, request) = common::repository();
            let (admitted, _) = manager.accept(request).unwrap();
            let work = manager.begin(&admitted.id, TurnMode::Start).unwrap();
            let turn_id = seed_turn_row(&manager.store, &admitted.id);
            let gate = tmp.path().join("gate");
            let wrapper = create_wrapped_fake_cli(
                tmp.path(),
                &format!(
                    r#"#!/bin/sh
printf '{{"type":"thread.started","thread_id":"sup-pos"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
/bin/sleep 60
rc=$?
if [ "$rc" -ne 0 ]; then
    printf 'child_rc=%s\n' "$rc" > recovered.txt
    exit 0
fi
exit 1
"#,
                    gate = gate.display()
                ),
            );
            let code = run_supervised_stall_loop(
                &wrapper,
                &gate,
                &work,
                &tmp.path().join("state"),
                &manager.store,
                turn_id,
            );
            assert_eq!(code, 0, "fake CLI should finish normally after child ends");
            let marker = std::fs::read_to_string(work.workspace.cwd.join("recovered.txt"))
                .expect("fake CLI should write recovery file");
            assert!(marker.starts_with("child_rc=") && marker.trim() != "child_rc=0");
            let events = stuck_command_events(&manager.store);
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].0, turn_id);
            assert!(events[0].1.ended);
            assert!(
                events[0].1.command_line.contains("sleep")
                    && events[0].1.command_line.contains("60"),
                "record should name child: {}",
                events[0].1.command_line
            );
            let host_msgs: Vec<_> = manager
                .store
                .hub_messages("hub")
                .unwrap()
                .into_iter()
                .filter(|m| m.source == "host")
                .collect();
            assert_eq!(host_msgs.len(), 1);
            assert!(host_msgs[0].text.contains(&admitted.id));
            assert!(host_msgs[0].text.contains("sleep"));
        }

        // 2. Negative case: child burning CPU (busy loop) is not touched past limit.
        {
            let (tmp, manager, request) = common::repository();
            let (admitted, _) = manager.accept(request).unwrap();
            let work = manager.begin(&admitted.id, TurnMode::Start).unwrap();
            let turn_id = seed_turn_row(&manager.store, &admitted.id);
            let gate = tmp.path().join("gate");
            let wrapper = create_wrapped_fake_cli(
                tmp.path(),
                &format!(
                    r#"#!/bin/sh
printf '{{"type":"thread.started","thread_id":"sup-neg-cpu"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
python3 -c 'import time; end = time.monotonic() + 1.6
x = 0
while time.monotonic() < end:
    x = (x + 1) & 0xffff
'
rc=$?
[ "$rc" -eq 0 ] && printf 'ok\n' > busy-ok.txt && exit 0
exit "$rc"
"#,
                    gate = gate.display()
                ),
            );
            let code = run_supervised_stall_loop(
                &wrapper,
                &gate,
                &work,
                &tmp.path().join("state"),
                &manager.store,
                turn_id,
            );
            assert_eq!(code, 0);
            assert!(work.workspace.cwd.join("busy-ok.txt").is_file());
            assert!(stuck_command_events(&manager.store).is_empty());
        }

        // 3. Negative case: CLI keeps printing while child sleeps -> not touched past limit.
        {
            let (tmp, manager, request) = common::repository();
            let (admitted, _) = manager.accept(request).unwrap();
            let work = manager.begin(&admitted.id, TurnMode::Start).unwrap();
            let turn_id = seed_turn_row(&manager.store, &admitted.id);
            let gate = tmp.path().join("gate");
            let wrapper = create_wrapped_fake_cli(
                tmp.path(),
                &format!(
                    r#"#!/bin/sh
printf '{{"type":"thread.started","thread_id":"sup-neg-print"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
/bin/sleep 30 &
child_pid=$!
i=0
while [ "$i" -lt 9 ]; do
    /bin/sleep 0.2
    printf 'tick %s\n' "$i"
    i=$((i + 1))
done
if kill -0 "$child_pid" 2>/dev/null; then
    kill "$child_pid" 2>/dev/null
    wait "$child_pid" 2>/dev/null
    printf 'alive\n' > print-ok.txt
    exit 0
fi
exit 1
"#,
                    gate = gate.display()
                ),
            );
            let code = run_supervised_stall_loop(
                &wrapper,
                &gate,
                &work,
                &tmp.path().join("state"),
                &manager.store,
                turn_id,
            );
            assert_eq!(code, 0);
            assert!(work.workspace.cwd.join("print-ok.txt").is_file());
            assert!(stuck_command_events(&manager.store).is_empty());
        }

        // 4. Negative case: turn writing files outside target/ while child sleeps -> not touched.
        {
            let (tmp, manager, request) = common::repository();
            let (admitted, _) = manager.accept(request).unwrap();
            let work = manager.begin(&admitted.id, TurnMode::Start).unwrap();
            let turn_id = seed_turn_row(&manager.store, &admitted.id);
            let gate = tmp.path().join("gate");
            let wrapper = create_wrapped_fake_cli(
                tmp.path(),
                &format!(
                    r#"#!/bin/sh
printf '{{"type":"thread.started","thread_id":"sup-neg-write"}}\n'
while [ ! -f '{gate}' ]; do /bin/sleep 0.01; done
/bin/sleep 30 &
child_pid=$!
i=0
while [ "$i" -lt 9 ]; do
    /bin/sleep 0.2
    printf 'step %s\n' "$i" >> progress.txt
    i=$((i + 1))
done
if kill -0 "$child_pid" 2>/dev/null; then
    kill "$child_pid" 2>/dev/null
    wait "$child_pid" 2>/dev/null
    printf 'alive\n' > write-ok.txt
    exit 0
fi
exit 1
"#,
                    gate = gate.display()
                ),
            );
            let code = run_supervised_stall_loop(
                &wrapper,
                &gate,
                &work,
                &tmp.path().join("state"),
                &manager.store,
                turn_id,
            );
            assert_eq!(code, 0);
            assert!(work.workspace.cwd.join("write-ok.txt").is_file());
            assert!(stuck_command_events(&manager.store).is_empty());
        }
    }

    #[cfg(target_os = "macos")]
    fn create_fifo(path: &Path) {
        let status = std::process::Command::new("/usr/bin/mkfifo")
            .arg(path)
            .status()
            .expect("mkfifo should succeed");
        assert!(status.success(), "mkfifo failed for {}", path.display());
    }

    #[cfg(target_os = "macos")]
    fn send_listener_stop(port: u16) -> String {
        use std::{
            io::{BufRead, BufReader, Write},
            net::{SocketAddr, TcpStream},
        };
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
            .expect("listener should still accept loopback TCP connections");
        stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(3))).ok();
        stream.write_all(b"stop\n").unwrap();
        stream.flush().unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        reply
    }

    #[cfg(target_os = "macos")]
    fn send_fifo_line(path: &Path, line: &[u8]) {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("fifo open for write should succeed");
        f.write_all(line).unwrap();
        f.flush().unwrap();
    }

    #[cfg(target_os = "macos")]
    const PY_IDLE_LISTENER: &str = r#"
import os, select, socket, sys
ready_fifo = sys.argv[1] if len(sys.argv) > 1 else ""
stop_fifo = sys.argv[2] if len(sys.argv) > 2 else ""
srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", 0))
srv.listen(1)
port = srv.getsockname()[1]
stop_fd = os.open(stop_fifo, os.O_RDWR) if stop_fifo else None
if ready_fifo:
    with open(ready_fifo, "w") as f:
        f.write(f"READY:{port}:{os.getpid()}\n")
print(f"READY:{port}:{os.getpid()}", flush=True)
wait_fds = [srv] + ([stop_fd] if stop_fd is not None else [])
readable, _, _ = select.select(wait_fds, [], [])
if stop_fd is not None and stop_fd in readable:
    os.read(stop_fd, 64)
elif srv in readable:
    conn, _ = srv.accept()
    data = conn.recv(64)
    if data.strip() == b"stop":
        conn.sendall(b"bye\n")
    conn.close()
if stop_fd is not None:
    os.close(stop_fd)
srv.close()
"#;

    #[cfg(target_os = "macos")]
    struct TestPidGuard(Vec<polyclave_os::ProcessIdentity>);
    #[cfg(target_os = "macos")]
    impl TestPidGuard {
        fn track(&mut self, pid: u32) {
            if let Ok(Some(identity)) = polyclave_os::process_identity(pid) {
                self.0.push(identity);
            }
        }
    }
    #[cfg(target_os = "macos")]
    impl Drop for TestPidGuard {
        fn drop(&mut self) {
            for identity in &self.0 {
                let _ = polyclave_os::stop_single_process(identity, None);
            }
        }
    }

    #[cfg(target_os = "macos")]
    struct ListenerCase<'a> {
        wrapper: &'a Path,
        gate_fifo: &'a Path,
        stop_fifo: &'a Path,
        work: &'a polyclave_core::runs::RunWork,
        state: &'a Path,
        store: &'a polyclave_store::Store,
        turn_id: i64,
        expect_sibling_stop: bool,
    }

    /// Runs the real `spawn_supervised` + `/bin/sh` wrapper `exec`ing a
    /// differently named fake CLI + `OsStallProbe` + `StallWatcher` loop using
    /// FIFO barriers, channel events, and bounded deadlines (no fixed sleeps).
    #[cfg(target_os = "macos")]
    fn run_supervised_listener_case(case: ListenerCase<'_>) -> (i32, u32, u32, u16) {
        let ListenerCase {
            wrapper,
            gate_fifo,
            stop_fifo,
            work,
            state,
            store,
            turn_id,
            expect_sibling_stop,
        } = case;
        use polyclave_core::stall::{
            record_stuck_command, redact_command_line, OsStallProbe, StallWatcher,
        };
        use polyclave_os::{
            inspect_network_sockets, spawn_supervised, NetworkSocketStatus, SpawnSpec,
            TURN_SCOPE_ENV,
        };
        use std::{
            ffi::OsString,
            io::{BufRead, Write},
            time::Instant,
        };

        let worktree = &work.workspace.cwd;
        let repo = &work.id.run.repo;
        let run_id = work.run.id.as_str();

        let turn_scope = format!("test-stall-listen-{}", uuid::Uuid::new_v4());
        let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        env.push((OsString::from(TURN_SCOPE_ENV), OsString::from(&turn_scope)));
        let released = state.join(format!("turn-{turn_id}.released"));
        let spec = SpawnSpec {
            supervisor: PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
            worker: wrapper.to_path_buf(),
            args: Vec::new(),
            cwd: worktree.to_path_buf(),
            env,
            released,
        };
        let mut supervised = spawn_supervised(&spec).unwrap();
        let root_pid = supervised.identity().pid;
        supervised.go(b"go").unwrap();

        let probe = OsStallProbe::new(
            Some(turn_scope),
            Some(root_pid),
            worktree.to_path_buf(),
            repo.to_path_buf(),
        );
        let reader_scope = probe.scope();
        let gate_path = gate_fifo.to_path_buf();
        let (tx, rx) = mpsc::channel::<String>();
        let mut stdout = supervised.take_stdout().unwrap();
        let reader = std::thread::spawn(move || {
            let mut line = String::new();
            let mut opened_gate = false;
            loop {
                line.clear();
                match stdout.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        reader_scope.capture_baseline();
                        if !opened_gate {
                            opened_gate = true;
                            if let Ok(mut f) =
                                std::fs::OpenOptions::new().write(true).open(&gate_path)
                            {
                                let _ = f.write_all(b"go\n");
                            }
                        }
                        let _ = tx.send(line.trim_end().to_owned());
                    }
                }
            }
        });

        let mut watcher = StallWatcher::new(
            StallWatchConfig {
                limit: TEST_STALL_LIMIT,
                cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
                poll_interval: TEST_POLL_INTERVAL,
                auto_stop: true,
            },
            probe,
        );

        let deadline = Instant::now() + OUTER_TIMEOUT;
        let hold_beyond = TEST_STALL_LIMIT + TEST_POLL_INTERVAL * 4;
        let mut next_poll_at = Instant::now() + TEST_POLL_INTERVAL;
        let mut shell_pid: Option<u32> = None;
        let mut listener_info: Option<(u16, u32, Instant)> = None;
        let mut post_limit_polls = 0usize;
        let mut stopped_listener = false;
        let mut guard = TestPidGuard(Vec::new());

        let code = loop {
            assert!(
                Instant::now() < deadline,
                "supervised listener turn hung past outer timeout ({OUTER_TIMEOUT:?})"
            );
            let wait = next_poll_at.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(line) => {
                    if let Some(rest) = line.strip_prefix("SHELL:") {
                        if let Ok(pid) = rest.parse::<u32>() {
                            shell_pid = Some(pid);
                            guard.track(pid);
                        }
                    } else if let Some(rest) = line.strip_prefix("READY:") {
                        if let Some((p, pid_s)) = rest.split_once(':') {
                            let port: u16 = p.parse().unwrap();
                            let lpid: u32 = pid_s.parse().unwrap();
                            guard.track(lpid);
                            listener_info = Some((port, lpid, Instant::now()));
                        }
                    }
                    watcher.on_output(Instant::now());
                    next_poll_at = Instant::now() + TEST_POLL_INTERVAL;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let now = Instant::now();
                    if let Some(action) = watcher.poll(now) {
                        let command_line =
                            redact_command_line(&action.target.command_line, worktree, state, &[]);
                        let record = StuckCommandRecord {
                            run_id: run_id.to_owned(),
                            turn_id,
                            command_line: command_line.clone(),
                            pid: action.target.pid,
                            duration_stuck_secs: action.duration_stuck.as_secs(),
                            ended: action.ended,
                        };
                        record_stuck_command(store, "hub", &record).unwrap();
                        assert!(
                            expect_sibling_stop,
                            "idle listener or its supervising parent was stopped unexpectedly: {record:?}"
                        );
                        assert!(action.ended, "stuck sibling should have been ended");
                        assert!(
                            command_line.contains("sleep") && command_line.contains("60"),
                            "expected stuck sibling sleep 60, got: {command_line}"
                        );
                        let (_, lpid, _) =
                            listener_info.expect("listener must be ready before sibling stop");
                        let spid = shell_pid.expect("shell pid must be known");
                        assert_eq!(
                            inspect_network_sockets(lpid),
                            NetworkSocketStatus::ListeningTcp,
                            "listener must remain listening when sibling is stopped"
                        );
                        assert!(
                            polyclave_os::process_identity(spid).unwrap().is_some(),
                            "supervising parent shell must remain alive"
                        );
                        if !stopped_listener {
                            send_fifo_line(stop_fifo, b"stop\n");
                            stopped_listener = true;
                        }
                    } else if !expect_sibling_stop && !stopped_listener {
                        if let Some((_, lpid, ready_at)) = listener_info {
                            if now.saturating_duration_since(ready_at) >= hold_beyond {
                                post_limit_polls += 1;
                                if post_limit_polls >= 3 {
                                    assert_eq!(
                                        inspect_network_sockets(lpid),
                                        NetworkSocketStatus::ListeningTcp,
                                        "idle listener should still be ListeningTcp past limit"
                                    );
                                    let spid = shell_pid.expect("shell pid must be known");
                                    assert!(
                                        polyclave_os::process_identity(spid).unwrap().is_some(),
                                        "supervising parent shell should still be alive past limit"
                                    );
                                    send_fifo_line(stop_fifo, b"stop\n");
                                    stopped_listener = true;
                                }
                            }
                        }
                    }
                    next_poll_at = now + TEST_POLL_INTERVAL;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {}
            }
            if let Some(code) = supervised.try_wait().unwrap() {
                break code;
            }
        };
        let _ = reader.join();
        // Child exited cleanly; disarm guard so we don't signal recycled PIDs.
        guard.0.clear();
        let (port, lpid, _) = listener_info.expect("listener should have started");
        let spid = shell_pid.expect("shell should have reported pid");
        assert!(
            stopped_listener,
            "listener shutdown handshake must have run"
        );
        (code, spid, lpid, port)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn supervised_macos_idle_listener_and_supervisor_survive_and_stop_only_stuck_sibling() {
        // 1. Idle ephemeral loopback TCP listener under a supervising subshell survives
        //    beyond TEST_STALL_LIMIT without stuck_command and cleans up normally.
        {
            let (tmp, manager, request) = common::repository();
            let (admitted, _) = manager.accept(request).unwrap();
            let work = manager.begin(&admitted.id, TurnMode::Start).unwrap();
            let turn_id = seed_turn_row(&manager.store, &admitted.id);
            let gate = tmp.path().join("gate-listen.fifo");
            let ready = tmp.path().join("ready-listen.fifo");
            let stop = tmp.path().join("stop-listen.fifo");
            let listener_py = tmp.path().join("idle_listener.py");
            create_fifo(&gate);
            create_fifo(&ready);
            create_fifo(&stop);
            std::fs::write(&listener_py, PY_IDLE_LISTENER).unwrap();
            let wrapper = create_wrapped_fake_cli(
                tmp.path(),
                &format!(
                    r#"#!/bin/sh
printf '{{"type":"thread.started","thread_id":"sup-listen-idle"}}\n'
read _ < '{gate}'
/bin/sh -c 'printf "SHELL:%s\n" "$$"; python3 -u "{py}" "{ready}" "{stop}"' &
sh_pid=$!
read _ < '{ready}'
wait "$sh_pid"
rc=$?
exit "$rc"
"#,
                    gate = gate.display(),
                    ready = ready.display(),
                    stop = stop.display(),
                    py = listener_py.display(),
                ),
            );
            let (code, _shell_pid, listener_pid, _port) =
                run_supervised_listener_case(ListenerCase {
                    wrapper: &wrapper,
                    gate_fifo: &gate,
                    stop_fifo: &stop,
                    work: &work,
                    state: &tmp.path().join("state"),
                    store: &manager.store,
                    turn_id,
                    expect_sibling_stop: false,
                });
            assert_eq!(code, 0, "idle listener turn should exit cleanly");
            assert!(
                polyclave_os::process_identity(listener_pid)
                    .unwrap()
                    .is_none(),
                "listener process should be gone after normal shutdown"
            );
            assert!(
                stuck_command_events(&manager.store).is_empty(),
                "idle listener must not emit stuck_command"
            );
            assert!(manager
                .store
                .hub_messages("hub")
                .unwrap()
                .iter()
                .all(|m| m.source != "host"));
        }

        // 2. Mixed tree under the same supervising subshell: idle listener + unrelated
        //    stuck sibling (/bin/sleep 60). Only the stuck sibling is stopped; the
        //    listener and supervising shell survive and finish cleanly.
        {
            let (tmp, manager, request) = common::repository();
            let (admitted, _) = manager.accept(request).unwrap();
            let work = manager.begin(&admitted.id, TurnMode::Start).unwrap();
            let turn_id = seed_turn_row(&manager.store, &admitted.id);
            let gate = tmp.path().join("gate-mixed.fifo");
            let ready = tmp.path().join("ready-mixed.fifo");
            let stop = tmp.path().join("stop-mixed.fifo");
            let listener_py = tmp.path().join("idle_listener.py");
            create_fifo(&gate);
            create_fifo(&ready);
            create_fifo(&stop);
            std::fs::write(&listener_py, PY_IDLE_LISTENER).unwrap();
            let wrapper = create_wrapped_fake_cli(
                tmp.path(),
                &format!(
                    r#"#!/bin/sh
printf '{{"type":"thread.started","thread_id":"sup-listen-mixed"}}\n'
read _ < '{gate}'
/bin/sh -c '
    printf "SHELL:%s\n" "$$"
    python3 -u "{py}" "{ready}" "{stop}" &
    lpid=$!
    read _ < "{ready}"
    /bin/sleep 60
    sleep_rc=$?
    wait "$lpid"
    listen_rc=$?
    if [ "$sleep_rc" -ne 0 ] && [ "$listen_rc" -eq 0 ]; then
        printf "sleep_rc=%s\nlisten_rc=%s\n" "$sleep_rc" "$listen_rc" > mixed-ok.txt
        exit 0
    fi
    exit 1
'
exit $?
"#,
                    gate = gate.display(),
                    ready = ready.display(),
                    stop = stop.display(),
                    py = listener_py.display(),
                ),
            );
            let (code, _shell_pid, listener_pid, _port) =
                run_supervised_listener_case(ListenerCase {
                    wrapper: &wrapper,
                    gate_fifo: &gate,
                    stop_fifo: &stop,
                    work: &work,
                    state: &tmp.path().join("state"),
                    store: &manager.store,
                    turn_id,
                    expect_sibling_stop: true,
                });
            assert_eq!(code, 0, "mixed listener+sibling turn should exit cleanly");
            let ok = std::fs::read_to_string(work.workspace.cwd.join("mixed-ok.txt"))
                .expect("mixed-ok.txt should confirm sibling ended and listener returned 0");
            assert!(
                ok.contains("sleep_rc=")
                    && !ok.contains("sleep_rc=0\n")
                    && ok.contains("listen_rc=0"),
                "unexpected mixed-ok contents: {ok:?}"
            );
            assert!(
                polyclave_os::process_identity(listener_pid)
                    .unwrap()
                    .is_none(),
                "listener process should be gone after normal shutdown"
            );
            let events = stuck_command_events(&manager.store);
            assert_eq!(events.len(), 1, "expected only 1 stuck_command event");
            assert_eq!(events[0].0, turn_id);
            assert!(events[0].1.ended);
            assert!(
                events[0].1.command_line.contains("sleep")
                    && events[0].1.command_line.contains("60"),
                "expected sleep 60, got {}",
                events[0].1.command_line
            );
            let host_msgs: Vec<_> = manager
                .store
                .hub_messages("hub")
                .unwrap()
                .into_iter()
                .filter(|m| m.source == "host")
                .collect();
            assert_eq!(host_msgs.len(), 1);
            assert!(host_msgs[0].text.contains("sleep"));
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_idle_listener_runner_script(gate: &Path, ready: &Path, listener_py: &Path) -> String {
        format!(
            r#"#!/bin/sh
if [ -f listener-survived.txt ]; then
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
if [ -f listener-attempt-started.txt ]; then
    exit 1
fi
printf 'started\n' > listener-attempt-started.txt
printf '{{"type":"thread.started","thread_id":"stall-listen-runner"}}\n'
read _ < '{gate}'
/bin/sh -c 'python3 -u "{py}" "{ready}" >/dev/null' &
sh_pid=$!
IFS= read -r ready_line < '{ready}'
printf '{{"type":"item.completed","item":{{"type":"agent_message","text":"%s"}}}}\n' "$ready_line"
wait "$sh_pid"
rc=$?
printf '%s\n' "$rc" > listener-rc.txt
if [ "$rc" -eq 0 ]; then
    printf 'ok\n' > listener-survived.txt
    printf '{{"type":"turn.completed"}}\n'
    exit 0
fi
exit "$rc"
"#,
            gate = gate.display(),
            ready = ready.display(),
            py = listener_py.display(),
        )
    }

    #[cfg(target_os = "macos")]
    struct ListenerDiagState<'a> {
        phase: &'a str,
        outcome: &'a str,
        gate_triggered: bool,
        gate_opened: bool,
        ready_seen: bool,
        stop_replied: bool,
    }

    #[cfg(target_os = "macos")]
    type TurnDiagRow = (
        i64,
        String,
        String,
        Option<i32>,
        Option<String>,
        Option<String>,
    );

    #[cfg(target_os = "macos")]
    fn listener_turn_diagnostics(
        store: &polyclave_store::Store,
        run_id: &str,
        state: ListenerDiagState<'_>,
    ) -> String {
        let turns: Vec<TurnDiagRow> = store
            .read(|db| {
                let mut stmt = db.prepare(
                    "SELECT id, mode, status, exit_code, end_reason, writer_check \
                     FROM turns WHERE run_id=?1 ORDER BY id ASC LIMIT 8",
                )?;
                let rows = stmt
                    .query_map([run_id], |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .unwrap_or_default();
        let worktree: Option<PathBuf> = store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT worktree_path FROM attempts WHERE run_id=?1 ORDER BY id DESC LIMIT 1",
                    [run_id],
                    |row| row.get::<_, String>(0),
                )?)
            })
            .ok()
            .map(PathBuf::from);
        let started = worktree
            .as_ref()
            .is_some_and(|wt| wt.join("listener-attempt-started.txt").is_file());
        let survived = worktree
            .as_ref()
            .is_some_and(|wt| wt.join("listener-survived.txt").is_file());
        let listener_rc = worktree.as_ref().and_then(|wt| {
            std::fs::read_to_string(wt.join("listener-rc.txt"))
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok())
        });
        let stuck: Vec<(i64, u32, u64, bool)> = stuck_command_events(store)
            .into_iter()
            .take(8)
            .map(|(tid, rec)| (tid, rec.pid, rec.duration_stuck_secs, rec.ended))
            .collect();
        let host_msg_count = store
            .hub_messages("hub")
            .map(|msgs| msgs.into_iter().filter(|m| m.source == "host").count())
            .unwrap_or(0);
        format!(
            "phase={} outcome={} gate_triggered={} gate_opened={} ready_seen={} stop_replied={} \
             started_marker={} survived_marker={} listener_rc={listener_rc:?} \
             turns={turns:?} stuck_events={stuck:?} host_msg_count={host_msg_count}",
            state.phase,
            state.outcome,
            state.gate_triggered,
            state.gate_opened,
            state.ready_seen,
            state.stop_replied,
            started,
            survived,
        )
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_idle_listener_fixture_reentry_does_not_block_or_mask_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let gate = tmp.path().join("gate-runner.fifo");
        let ready = tmp.path().join("ready-runner.fifo");
        let listener_py = tmp.path().join("idle_listener.py");
        create_fifo(&gate);
        create_fifo(&ready);
        std::fs::write(&listener_py, PY_IDLE_LISTENER).unwrap();
        let wrapper = create_wrapped_fake_cli(
            tmp.path(),
            &macos_idle_listener_runner_script(&gate, &ready, &listener_py),
        );

        let run_once = |cwd: &Path, out_name: &str| -> (std::process::ExitStatus, String) {
            let stdout_path = tmp.path().join(out_name);
            let mut child = std::process::Command::new(&wrapper)
                .current_dir(cwd)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::from(
                    std::fs::File::create(&stdout_path).unwrap(),
                ))
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let mut guard = TestPidGuard(Vec::new());
            guard.track(child.id());
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(child.wait());
            });
            let status = match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(status)) => {
                    guard.0.clear();
                    status
                }
                Ok(Err(err)) => panic!("wrapper wait failed: {err}"),
                Err(_) => {
                    drop(guard);
                    panic!("fixture re-entry blocked on consumed gate FIFO");
                }
            };
            let out = std::fs::read_to_string(&stdout_path).unwrap_or_default();
            (status, out)
        };

        // Failed Turn 1 simulation: started marker present, survived marker absent.
        // Re-entry must exit non-zero immediately without touching the one-use gate.
        let failed_cwd = tmp.path().join("failed-turn1");
        std::fs::create_dir_all(&failed_cwd).unwrap();
        std::fs::write(
            failed_cwd.join("listener-attempt-started.txt"),
            b"started\n",
        )
        .unwrap();
        let (status, out) = run_once(&failed_cwd, "failed-reentry.out");
        assert!(
            !status.success(),
            "re-entry after failed Turn 1 must not succeed"
        );
        assert!(!failed_cwd.join("listener-survived.txt").exists());
        assert!(
            !out.contains("turn.completed"),
            "re-entry after failed Turn 1 must not emit turn.completed"
        );

        // Succeeded Turn 1 simulation: both markers present. Re-entry exits 0 cleanly.
        let ok_cwd = tmp.path().join("ok-turn1");
        std::fs::create_dir_all(&ok_cwd).unwrap();
        std::fs::write(ok_cwd.join("listener-attempt-started.txt"), b"started\n").unwrap();
        std::fs::write(ok_cwd.join("listener-survived.txt"), b"ok\n").unwrap();
        let (status, out) = run_once(&ok_cwd, "ok-reentry.out");
        assert!(
            status.success(),
            "re-entry after succeeded Turn 1 must exit 0"
        );
        assert!(out.contains("\"type\":\"turn.completed\""));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn idle_macos_tcp_listener_survives_beyond_limit_via_turn_runner() {
        let (tmp, manager, request) = common::repository();
        let gate = tmp.path().join("gate-runner.fifo");
        let ready = tmp.path().join("ready-runner.fifo");
        let listener_py = tmp.path().join("idle_listener.py");
        create_fifo(&gate);
        create_fifo(&ready);
        std::fs::write(&listener_py, PY_IDLE_LISTENER).unwrap();
        let fake_cli = create_wrapped_fake_cli(
            tmp.path(),
            &macos_idle_listener_runner_script(&gate, &ready, &listener_py),
        );

        let (ready_tx, ready_rx) = mpsc::channel::<(u16, u32)>();
        let gate_for_cb = gate.clone();
        let user_codex = tmp.path().join("user-codex");
        std::fs::create_dir_all(&user_codex).unwrap();
        let gate_triggered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate_opened = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate_triggered_cb = gate_triggered.clone();
        let gate_opened_cb = gate_opened.clone();
        let text_buf = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let runner = TurnRunner::new(
            manager.clone(),
            &tmp.path().join("state"),
            "stall-listen-runner-test".into(),
            RunnerConfig {
                supervisor: PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: fake_cli,
                claude: "unavailable".into(),
                worker_isolation: None,
            },
            move |_, ev| match ev {
                polyclave_proto::AgentEvent::Session { .. } => {
                    if !gate_triggered_cb.swap(true, std::sync::atomic::Ordering::AcqRel) {
                        let gate_path = gate_for_cb.clone();
                        let gate_opened_thread = gate_opened_cb.clone();
                        std::thread::spawn(move || {
                            use std::io::Write;
                            if let Ok(mut f) =
                                std::fs::OpenOptions::new().write(true).open(&gate_path)
                            {
                                if f.write_all(b"go\n").is_ok() {
                                    gate_opened_thread
                                        .store(true, std::sync::atomic::Ordering::Release);
                                }
                            }
                        });
                    }
                }
                polyclave_proto::AgentEvent::TextDelta { text } => {
                    let mut buf = text_buf.lock().unwrap_or_else(|e| e.into_inner());
                    buf.push_str(&text);
                    if let Some(pos) = buf.find("READY:") {
                        let tail = buf[pos + "READY:".len()..].trim();
                        if let Some((p, pid_s)) = tail.split_once(':') {
                            let pid_tok = pid_s
                                .split(|c: char| !c.is_ascii_digit())
                                .next()
                                .unwrap_or("");
                            if let (Ok(port), Ok(pid)) = (p.parse::<u16>(), pid_tok.parse::<u32>())
                            {
                                let _ = ready_tx.send((port, pid));
                                buf.clear();
                            }
                        }
                    }
                }
                _ => {}
            },
        )
        .unwrap()
        .with_codex_user_home(user_codex)
        .with_stall_config(StallWatchConfig {
            limit: TEST_STALL_LIMIT,
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: TEST_POLL_INTERVAL,
            auto_stop: true,
        });

        let (admitted, _) = manager.accept(request).unwrap();
        let diag = |phase, outcome, ready_seen, stop_replied| {
            listener_turn_diagnostics(
                &manager.store,
                &admitted.id,
                ListenerDiagState {
                    phase,
                    outcome,
                    gate_triggered: gate_triggered.load(std::sync::atomic::Ordering::Acquire),
                    gate_opened: gate_opened.load(std::sync::atomic::Ordering::Acquire),
                    ready_seen,
                    stop_replied,
                },
            )
        };
        let handle = runner
            .schedule(&admitted.id, TurnMode::Start, "run listener test".into())
            .unwrap();
        let (done_tx, done_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = done_tx.send(handle.join());
        });

        let (port, listener_pid) = match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(info) => info,
            Err(_) => {
                let outcome = match done_rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(Ok(Ok(run))) => format!("run:{:?}", run.status),
                    Ok(Ok(Err(_))) => "err".into(),
                    Ok(Err(_)) => "panic".into(),
                    Err(_) => "timeout".into(),
                };
                panic!(
                    "listener never reported ready; {}",
                    diag("wait_ready", &outcome, false, false)
                );
            }
        };
        let mut guard = TestPidGuard(Vec::new());
        guard.track(listener_pid);

        // Wait beyond TEST_STALL_LIMIT using channel timeout (no fixed sleep).
        let hold = TEST_STALL_LIMIT + Duration::from_millis(400);
        if let Ok(early) = done_rx.recv_timeout(hold) {
            let outcome = match early {
                Ok(Ok(run)) => format!("early_run:{:?}", run.status),
                Ok(Err(_)) => "early_err".into(),
                Err(_) => "early_panic".into(),
            };
            panic!(
                "turn finished early before listener hold elapsed; {}",
                diag("hold", &outcome, true, false)
            );
        }
        assert!(
            stuck_command_events(&manager.store).is_empty(),
            "idle listener must not trigger stuck_command; {}",
            diag("hold", "running", true, false)
        );
        assert_eq!(send_listener_stop(port).trim(), "bye");

        let mut guard = guard;
        let _run = match done_rx.recv_timeout(OUTER_TIMEOUT) {
            Ok(Ok(Ok(run))) => run,
            Ok(Ok(Err(_))) => {
                panic!("turn failed; {}", diag("wait_join", "err", true, true));
            }
            Ok(Err(_)) => {
                panic!(
                    "turn thread panicked; {}",
                    diag("wait_join", "panic", true, true)
                );
            }
            Err(_) => {
                let _ = runner.cancel(&admitted.id);
                let _ = runner.wait_idle(Duration::from_secs(5));
                panic!(
                    "turn hung past outer timeout ({OUTER_TIMEOUT:?}); {}",
                    diag("wait_join", "timeout", true, true)
                );
            }
        };
        guard.0.clear();
        let wt = attempt_worktree(&manager.store, &admitted.id);
        assert!(
            wt.join("listener-survived.txt").is_file(),
            "listener should have survived past limit; {}",
            diag("verify_result", "ok", true, true)
        );
        let (_, status, exit_code, end_reason) = first_turn_status(&manager.store, &admitted.id);
        assert_eq!(
            status,
            "completed",
            "{}",
            diag("verify_result", "ok", true, true)
        );
        assert_eq!(
            exit_code,
            Some(0),
            "{}",
            diag("verify_result", "ok", true, true)
        );
        assert_eq!(
            end_reason.as_deref(),
            Some("exit"),
            "{}",
            diag("verify_result", "ok", true, true)
        );
        assert!(
            stuck_command_events(&manager.store).is_empty(),
            "idle listener must not trigger stuck_command after shutdown; {}",
            diag("verify_result", "ok", true, true)
        );
        assert!(
            manager
                .store
                .hub_messages("hub")
                .unwrap()
                .iter()
                .all(|m| m.source != "host"),
            "idle listener must not send host messages; {}",
            diag("verify_result", "ok", true, true)
        );
    }
}

#[cfg(windows)]
mod windows_acceptance {
    use super::common;
    use polyclave_core::{
        runner::{RunnerConfig, TurnRunner},
        stall::{
            StallWatchConfig, StuckCommandRecord, STALL_CPU_GROWTH_THRESHOLD,
            STUCK_COMMAND_EVENT_KIND,
        },
    };
    use polyclave_proto::TurnMode;
    use std::{
        path::PathBuf,
        sync::mpsc,
        time::{Duration, Instant},
    };

    const OUTER_TIMEOUT: Duration = Duration::from_secs(120);

    #[test]
    fn stuck_child_is_ended_without_stopping_cli_and_recorded_windows() {
        let (tmp, manager, request) = common::repository();
        let gate = tmp.path().join("baseline-gate");
        let fake_cli = tmp.path().join("fake-codex.cmd");
        std::fs::write(
            &fake_cli,
            format!(
                "@echo off\r\n\
if exist recovered-after-child-failure.txt (\r\n\
  echo {{\"type\":\"turn.completed\"}}\r\n\
  exit /b 0\r\n\
)\r\n\
echo {{\"type\":\"thread.started\",\"thread_id\":\"stall-win-1\"}}\r\n\
:wait_gate\r\n\
if not exist \"{gate}\" (\r\n\
  ping -n 1 127.0.0.1 >nul\r\n\
  goto wait_gate\r\n\
)\r\n\
powershell -NoProfile -Command \"Start-Sleep -Seconds 60\"\r\n\
if not errorlevel 1 exit /b 1\r\n\
echo recovered> recovered-after-child-failure.txt\r\n\
echo {{\"type\":\"turn.completed\"}}\r\n\
exit /b 0\r\n",
                gate = gate.display()
            ),
        )
        .unwrap();
        let user_codex = tmp.path().join("user-codex");
        std::fs::create_dir_all(&user_codex).unwrap();
        let runner = TurnRunner::new(
            manager.clone(),
            &tmp.path().join("state"),
            "stall-win-test".into(),
            RunnerConfig {
                supervisor: PathBuf::from(env!("CARGO_BIN_EXE_polyclave-fake-agent")),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: fake_cli,
                claude: "unavailable".into(),
                worker_isolation: None,
            },
            move |_, ev| {
                if matches!(ev, polyclave_proto::AgentEvent::Session { .. }) {
                    let _ = std::fs::write(&gate, b"go");
                }
            },
        )
        .unwrap()
        .with_codex_user_home(user_codex)
        .with_stall_config(StallWatchConfig {
            limit: Duration::from_secs(2),
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: Duration::from_millis(100),
            auto_stop: true,
        });
        let (admitted, _) = manager.accept(request).unwrap();
        let started_at = Instant::now();
        let handle = runner
            .schedule(&admitted.id, TurnMode::Start, "run test".into())
            .unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(handle.join());
        });
        match rx.recv_timeout(OUTER_TIMEOUT) {
            Ok(Ok(Ok(_))) => {
                eprintln!(
                    "windows stall acceptance: schedule->turn finish elapsed={:?}",
                    started_at.elapsed()
                );
            }
            Ok(Ok(Err(err))) => {
                eprintln!(
                    "windows stall acceptance: schedule->turn failed elapsed={:?}",
                    started_at.elapsed()
                );
                panic!("turn failed: {err}");
            }
            Ok(Err(_)) => {
                eprintln!(
                    "windows stall acceptance: schedule->turn panicked elapsed={:?}",
                    started_at.elapsed()
                );
                panic!("turn thread panicked");
            }
            Err(_) => {
                eprintln!(
                    "windows stall acceptance: outer timeout ({OUTER_TIMEOUT:?}) elapsed={:?}",
                    started_at.elapsed()
                );
                let _ = runner.cancel(&admitted.id);
                let _ = runner.wait_idle(Duration::from_secs(5));
                panic!("windows stall test hung past outer timeout");
            }
        }
        let wt: String = manager
            .store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT worktree_path FROM attempts WHERE run_id=?1 ORDER BY id DESC LIMIT 1",
                    [&admitted.id],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        assert!(PathBuf::from(wt)
            .join("recovered-after-child-failure.txt")
            .is_file());
        let events: Vec<String> = manager
            .store
            .read(|db| {
                let mut stmt = db.prepare("SELECT payload_json FROM events WHERE event_kind=?1")?;
                let rows = stmt
                    .query_map([STUCK_COMMAND_EVENT_KIND], |r| r.get(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .unwrap();
        assert_eq!(events.len(), 1);
        let rec: StuckCommandRecord = serde_json::from_str(&events[0]).unwrap();
        eprintln!(
            "windows stall acceptance: recorded duration_stuck_secs={}",
            rec.duration_stuck_secs
        );
        assert!(rec.ended);
        assert_eq!(rec.run_id, admitted.id);
    }
}
