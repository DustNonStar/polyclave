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

#[test]
fn broker_stop_unconfirmed_returns_typed_stop_unconfirmed() {
    use std::os::unix::fs::PermissionsExt;

    struct KillOnDrop(Vec<i32>);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            for &pid in &self.0 {
                let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }

    let scratch = tempfile::tempdir().unwrap();
    let cmd_pid_file = scratch.path().join("cmd.pid");
    let helper_pid_file = scratch.path().join("helper.pid");
    let proceed_file = scratch.path().join("proceed");
    let target_bin = scratch.path().join("git-helper-target");
    std::fs::write(
        &target_bin,
        format!(
            r#"#!/bin/sh
/bin/sh -c 'trap "" TERM; printf "%s\n" "$$" > "{0}.tmp" && mv "{0}.tmp" "{0}"; exec sleep 300' </dev/null >/dev/null 2>&1 &
printf '%s\n' "$$" > "{1}.tmp" && mv "{1}.tmp" "{1}"
while [ ! -f "{2}" ]; do :; done
exit 0
"#,
            helper_pid_file.display(),
            cmd_pid_file.display(),
            proceed_file.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&target_bin, std::fs::Permissions::from_mode(0o700)).unwrap();

    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", r#"exec "$@""#, "vendor-git"])
        .arg(&target_bin);

    let deadline = Instant::now() + Duration::from_secs(10);
    let helper_pid = Cell::new(None);
    let err = cancellable_output(command, scratch.path(), || {
        if let (Ok(cmd_raw), Ok(helper_raw)) = (
            std::fs::read_to_string(&cmd_pid_file),
            std::fs::read_to_string(&helper_pid_file),
        ) {
            let cmd_pid: i32 = cmd_raw.trim().parse().unwrap();
            let h_pid: i32 = helper_raw.trim().parse().unwrap();
            helper_pid.set(Some(h_pid));
            std::fs::write(&proceed_file, b"go").unwrap();
            // Reap the direct child synchronously inside `check()` before
            // `cancellable_output` calls `child.drain()`, guaranteeing ECHILD.
            let mut status = 0;
            assert_eq!(unsafe { libc::waitpid(cmd_pid, &mut status, 0) }, cmd_pid);
            return Err(io::Error::from(ErrorKind::Interrupted));
        }
        assert!(Instant::now() < deadline, "wrapper did not report PIDs");
        Ok(())
    })
    .unwrap_err();

    let _cleanup = KillOnDrop(helper_pid.get().into_iter().collect());
    assert!(
        polyclave_os::is_stop_unconfirmed(&err),
        "expected typed StopUnconfirmed, got: {err}"
    );
}
