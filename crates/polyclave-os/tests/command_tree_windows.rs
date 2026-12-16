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

#[test]
fn managed_child_batch_launch_handles_spaces_and_rejects_percent_paths() {
    let dir = tempfile::tempdir().unwrap();
    let spaced_dir = dir.path().join("with spaces");
    std::fs::create_dir_all(&spaced_dir).unwrap();
    let script = spaced_dir.join("echo arg.cmd");
    std::fs::write(&script, "@echo off\r\necho ARG=%~1\r\n").unwrap();

    let mut ok_cmd = Command::new(&script);
    ok_cmd.arg("hello world path");
    let mut managed = ManagedChild::spawn(&mut ok_cmd).unwrap();
    let mut stdout = managed.take_stdout().unwrap();
    let mut out = String::new();
    stdout.read_to_string(&mut out).unwrap();
    assert_eq!(out.trim(), "ARG=hello world path");
    drop(managed);

    let mut bad_arg_cmd = Command::new(&script);
    bad_arg_cmd.arg("C:\\Users\\%TEMP%\\isolated");
    let err = ManagedChild::spawn(&mut bad_arg_cmd)
        .err()
        .expect("percent argument should be rejected");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

    let percent_dir = dir.path().join("dir%TEMP%name");
    std::fs::create_dir_all(&percent_dir).unwrap();
    let percent_script = percent_dir.join("run.cmd");
    std::fs::write(&percent_script, "@echo off\r\necho ok\r\n").unwrap();
    let mut bad_prog_cmd = Command::new(&percent_script);
    let err = ManagedChild::spawn(&mut bad_prog_cmd)
        .err()
        .expect("percent script path should be rejected");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn managed_child_batch_launch_preserves_bang_paths_and_args() {
    let dir = tempfile::tempdir().unwrap();
    let bang_dir = dir.path().join("bang!dir").join("!TEMP!");
    std::fs::create_dir_all(&bang_dir).unwrap();
    let script = bang_dir.join("echo.cmd");
    std::fs::write(
        &script,
        "@echo off\r\nset LOCAL_PROBE=EXPANDED\r\necho SCRIPT=%~0\r\necho ARG1=%~1\r\necho ARG2=%~2\r\necho ARG3=%~3\r\necho LITERAL=!LOCAL_PROBE!\r\n",
    )
    .unwrap();

    let mut cmd = Command::new(&script);
    cmd.env("POLYCLAVE_BANG_PROBE", "EXPANDED")
        .arg("!TEMP!")
        .arg("unmatched!arg")
        .arg(r"dir\!POLYCLAVE_BANG_PROBE!\bang!dir");
    let mut managed = ManagedChild::spawn(&mut cmd).unwrap();
    let mut stdout = managed.take_stdout().unwrap();
    let mut out = String::new();
    stdout.read_to_string(&mut out).unwrap();
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        vec![
            format!("SCRIPT={}", script.display()),
            "ARG1=!TEMP!".to_owned(),
            "ARG2=unmatched!arg".to_owned(),
            r"ARG3=dir\!POLYCLAVE_BANG_PROBE!\bang!dir".to_owned(),
            "LITERAL=!LOCAL_PROBE!".to_owned(),
        ]
    );
    drop(managed);
}

#[test]
fn managed_child_batch_launch_rejects_embedded_double_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("echo.cmd");
    std::fs::write(&script, "@echo off\r\necho ok\r\n").unwrap();

    let mut bad_arg_cmd = Command::new(&script);
    bad_arg_cmd.arg(r#"C:\Work\bad"arg\isolated"#);
    let err = ManagedChild::spawn(&mut bad_arg_cmd)
        .err()
        .expect("embedded quote argument should be rejected");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

    // NTFS rejects `"` in filenames on disk, so validate_batch_arg must fail closed
    // before spawning using the in-memory script paths.
    for ext in ["run.cmd", "run.bat"] {
        let bad_script = dir.path().join(r#"bad"dir"#).join(ext);
        let mut bad_prog_cmd = Command::new(&bad_script);
        let err = ManagedChild::spawn(&mut bad_prog_cmd)
            .err()
            .expect("embedded quote script path should be rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn broker_expiry_waits_for_a_live_helper_before_returning_the_deadline() {
    let scratch = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_os-fixture"));
    command
        .arg("tree")
        .env("OS_FIXTURE_LIFELINE", scratch.path());
    let observed = Cell::new(None);
    let deadline = Instant::now() + Duration::from_secs(10);
    let error = cancellable_output(command, scratch.path(), || {
        let stdout = std::fs::read_to_string(scratch.path().join("command.stdout"));
        if let Some(pid) = stdout.ok().as_deref().and_then(leaf_pid) {
            assert!(process_identity(pid)?.is_some());
            observed.set(Some(pid));
            return Err(io::ErrorKind::TimedOut.into());
        }
        assert!(Instant::now() < deadline, "helper did not report");
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(process_identity(observed.get().unwrap()).unwrap().is_none());
}
