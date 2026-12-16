#![cfg(unix)]

use polyclave_os::{cancellable_output, process_identity};
use std::{
    cell::Cell,
    io::{self, ErrorKind},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

fn broker(root: &Path, mode: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", r#"exec "$@""#, "vendor-cli"])
        .arg(env!("CARGO_BIN_EXE_os-fixture"))
        .arg(mode)
        .env("OS_FIXTURE_LIFELINE", root);
    command
}

fn leaf(output: &[u8]) -> Option<u32> {
    std::str::from_utf8(output)
        .ok()?
        .strip_suffix('\n')?
        .strip_prefix("leaf:")?
        .parse()
        .ok()
}

#[test]
fn broker_finishes_the_group_before_publishing_successful_output() {
    let scratch = tempfile::tempdir().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let output = cancellable_output(broker(scratch.path(), "orphan"), scratch.path(), || {
        if Instant::now() >= deadline {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(())
    })
    .unwrap();
    assert!(output.status.success());
    let pid = leaf(&output.stdout).expect("fixture announced a live helper");
    assert!(
        process_identity(pid).unwrap().is_none(),
        "helper {pid} survived"
    );
}

#[test]
fn broker_interruption_and_deadline_also_drain_the_group() {
    for cause in [ErrorKind::Interrupted, ErrorKind::TimedOut] {
        let scratch = tempfile::tempdir().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let observed = Cell::new(None);
        let result = cancellable_output(broker(scratch.path(), "tree"), scratch.path(), || {
            if let Ok(bytes) = std::fs::read(scratch.path().join("command.stdout")) {
                if let Some(pid) = leaf(&bytes) {
                    assert!(process_identity(pid)?.is_some());
                    observed.set(Some(pid));
                    return Err(io::Error::from(cause));
                }
            }
            assert!(Instant::now() < deadline, "no live helper observed");
            Ok(())
        });
        let error = result.unwrap_err();
        assert_eq!(error.kind(), cause, "{cause:?} round returned {error}");
        assert!(process_identity(observed.get().unwrap()).unwrap().is_none());
    }
}

#[test]
fn broker_keeps_a_plain_commands_status_and_files() {
    let scratch = tempfile::tempdir().unwrap();
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "printf out; printf err >&2; exit 17"]);
    let output = cancellable_output(command, scratch.path(), || Ok(())).unwrap();
    assert_eq!(output.status.code(), Some(17));
    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, b"err");
}
