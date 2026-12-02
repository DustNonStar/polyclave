#![cfg(windows)]
#![cfg(windows)]

use polyclave_os::{cancellable_output, process_identity, ManagedChild};
use std::{
    cell::Cell,
    io::{self, BufRead, BufReader, Read},
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};

fn leaf_pid(text: &str) -> Option<u32> {
    text.lines()
        .find_map(|line| line.strip_prefix("leaf:")?.trim().parse().ok())
}

#[test]
fn cancelling_broker_waits_for_git_like_descendant() {
    let scratch = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_os-fixture"));
    command.arg("tree");
    let leaf = Cell::new(None);
    let deadline = Instant::now() + Duration::from_secs(10);
    let result = cancellable_output(command, scratch.path(), || {
        let stdout = std::fs::read_to_string(scratch.path().join("command.stdout"));
        if let Some(pid) = stdout.ok().as_deref().and_then(leaf_pid) {
            assert!(process_identity(pid)?.is_some());
            leaf.set(Some(pid));
            return Err(io::ErrorKind::Interrupted.into());
        }
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert!(process_identity(leaf.get().unwrap()).unwrap().is_none());
}

#[test]
fn broker_normal_exit_drains_descendants_before_returning_stdout() {
    let scratch = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_os-fixture"));
    command.arg("orphan");
    let deadline = Instant::now() + Duration::from_secs(10);
    let output = cancellable_output(command, scratch.path(), || {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    })
    .unwrap();
    assert!(output.status.success());
    let pid = leaf_pid(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    assert!(process_identity(pid).unwrap().is_none());
}

#[test]
fn managed_child_kills_immediately_spawned_descendant_holding_pipes() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_os-fixture"));
    command.arg("pipe-orphan");
    let mut managed = ManagedChild::spawn(&mut command).unwrap();
    let stdin = managed.take_stdin().unwrap();
    let mut stdout = BufReader::new(managed.take_stdout().unwrap());

    // The parent exits immediately after spawning `leaf`, which inherits stdin
    // and stdout and writes `leaf:<pid>` directly onto the pipe.
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let pid = leaf_pid(&line).expect("descendant should report its pid");
    assert!(
        process_identity(pid).unwrap().is_some(),
        "descendant {pid} should be alive and holding pipes"
    );

    drop(stdin);
    drop(managed);

    assert!(
        process_identity(pid).unwrap().is_none(),
        "descendant {pid} survived ManagedChild drop"
    );

    // Verify stdout hits EOF promptly now that the Job Object killed the descendant.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut tail = Vec::new();
        let res = stdout.read_to_end(&mut tail);
        let _ = tx.send(res);
    });
    let eof = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("stdout pipe stayed open after ManagedChild drop")
        .unwrap();
    assert_eq!(eof, 0);
}
