use polyclave_os::{
    boot_epoch, canonical_real_path, process_identity, spawn_supervised, SpawnSpec,
};
use std::io::BufRead;
use std::path::{Path, PathBuf};

fn spec(root: &Path) -> SpawnSpec {
    let executable = PathBuf::from(env!("CARGO_BIN_EXE_os-fixture"));
    SpawnSpec {
        supervisor: executable.clone(),
        worker: executable,
        args: Vec::new(),
        cwd: canonical_real_path(root).unwrap(),
        env: std::env::vars_os()
            .filter(|(key, _)| key.eq_ignore_ascii_case("SYSTEMROOT"))
            .collect(),
        released: root.join("turn-test.released"),
    }
}

#[test]
fn close_before_go_never_spawns_worker() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(dir.path());
    let mut child = spawn_supervised(&spec).unwrap();
    assert_eq!(
        process_identity(child.identity().pid).unwrap().as_ref(),
        Some(child.identity())
    );
    child.cancel().unwrap();
    assert_eq!(child.wait().unwrap(), 125);
    assert!(!spec.released.exists());
}

#[test]
fn marker_is_written_before_worker_output_and_outlives_wrapper() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(dir.path());
    let mut child = spawn_supervised(&spec).unwrap();
    let mut out = child.take_stdout().unwrap();
    child.go(b"fixture message").unwrap();
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "worker:fixture message");
    assert_eq!(std::fs::read(&spec.released).unwrap(), b"released\n");
    assert_eq!(child.wait().unwrap(), 0);
    assert!(spec.released.exists());
}

#[test]
fn closing_the_control_handle_stops_a_released_worker() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = spec(dir.path());
    spec.args.push("hold".into());
    let mut child = spawn_supervised(&spec).unwrap();
    let mut out = child.take_stdout().unwrap();
    child.go(b"").unwrap();
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "worker-ready");
    child.cancel().unwrap();
    assert_ne!(child.wait().unwrap(), 0);
    assert!(spec.released.exists());
}

#[test]
fn platform_identity_and_canonical_path_are_stable() {
    assert_eq!(boot_epoch().unwrap(), boot_epoch().unwrap());
    let pid = std::process::id();
    assert_eq!(process_identity(pid).unwrap().unwrap().pid, pid);
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    let alias = root.path().join("alias");
    std::fs::create_dir(&target).unwrap();
    polyclave_os::prepare_isolated_link(&target, &alias).unwrap();
    assert_eq!(
        canonical_real_path(&target).unwrap(),
        canonical_real_path(&alias).unwrap()
    );
}

#[test]
fn host_kill_excludes_a_released_descendant() {
    use std::io::BufReader;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let mut host = Command::new(env!("CARGO_BIN_EXE_os-fixture"))
        .arg("host")
        .arg(dir.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(host.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let leaf = line.trim().strip_prefix("leaf:").unwrap().parse().unwrap();
    let id = process_identity(leaf).unwrap().unwrap();
    host.kill().unwrap();
    host.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while process_identity(leaf).unwrap().as_ref() == Some(&id) {
        assert!(Instant::now() < deadline, "descendant survived host death");
        std::thread::yield_now();
    }
    assert!(dir.path().join("turn-tree.released").exists());
}

#[test]
fn normal_exit_does_not_leave_background_group_members() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let mut spec = spec(dir.path());
    spec.args.push("orphan".into());
    let mut host = spawn_supervised(&spec).unwrap();
    let mut out = host.take_stdout().unwrap();
    host.go(b"").unwrap();
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let leaf = line.trim().strip_prefix("leaf:").unwrap().parse().unwrap();
    let id = process_identity(leaf).unwrap();
    let _ = host.wait().unwrap();
    if let Some(id) = id {
        let deadline = Instant::now() + Duration::from_secs(5);
        while process_identity(leaf).unwrap().as_ref() == Some(&id) {
            assert!(
                Instant::now() < deadline,
                "normal exit left a running descendant"
            );
            std::thread::yield_now();
        }
    }
}

#[cfg(unix)]
fn scripted_supervisor(root: &Path, mode: &str) -> SpawnSpec {
    use std::os::unix::fs::PermissionsExt;
    let mut spec = spec(root);
    let wrapper = root.join("vendor-supervisor");
    // The wrapper receives --supervisor-exec, a marker and the fixture binary.
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nprintf '%s\\n' \"$$\" > supervisor.pid\nexec \"$3\" {mode}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    spec.supervisor = wrapper;
    spec.env.push(("OS_FIXTURE_LIFELINE".into(), root.into()));
    spec
}

#[cfg(unix)]
#[test]
fn invalid_ready_reaps_the_noncooperating_wrapper_and_helper_before_return() {
    let dir = tempfile::tempdir().unwrap();
    let spec = scripted_supervisor(dir.path(), "tree");
    // The helper reports its PID instead of the expected ready line. The
    // supervisor waits on it and neither process observes EOF on the control pipe.
    let err = spawn_supervised(&spec).err().expect("malformed ready");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    let pid: u32 = std::fs::read_to_string(dir.path().join("supervisor.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(process_identity(pid).unwrap().is_none());
    assert_ne!(unsafe { libc::kill(-(pid as i32), 0) }, 0);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
    assert!(!spec.released.exists());
}

#[cfg(unix)]
#[test]
fn dropping_a_released_controller_waits_for_the_execed_workers_helper() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = spec(dir.path());
    spec.args = vec![
        "-c".into(),
        r#"exec "$@""#.into(),
        "vendor-cli".into(),
        spec.worker.into_os_string(),
        "tree".into(),
    ];
    spec.worker = "/bin/sh".into();
    spec.env
        .push(("OS_FIXTURE_LIFELINE".into(), dir.path().into()));
    let mut host = spawn_supervised(&spec).unwrap();
    let mut out = host.take_stdout().unwrap();
    host.go(b"").unwrap();
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let leaf = line.trim().strip_prefix("leaf:").unwrap().parse().unwrap();
    let identity = process_identity(leaf).unwrap().unwrap();
    drop(host);
    assert_ne!(process_identity(leaf).unwrap().as_ref(), Some(&identity));
    assert!(spec.released.exists());
}

#[cfg(unix)]
#[test]
fn cancellation_escalates_if_the_supervisor_ignores_control_eof() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let spec = scripted_supervisor(dir.path(), "ignore-control");
    let mut host = spawn_supervised(&spec).unwrap();
    let id = host.identity().clone();
    host.cancel().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = host.try_wait().unwrap() {
            assert_ne!(status, 0);
            break;
        }
        if Instant::now() >= deadline {
            host.kill_and_wait();
            panic!("uncooperative supervisor blocked cancellation");
        }
        std::thread::yield_now();
    }
    assert_ne!(process_identity(id.pid).unwrap().as_ref(), Some(&id));
    assert!(!spec.released.exists());
}

#[test]
fn cancellation_waits_for_the_helpers_exit_before_confirming_stop() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = spec(dir.path());
    spec.args.push("tree".into());
    spec.env
        .push(("OS_FIXTURE_LIFELINE".into(), dir.path().into()));
    let mut host = spawn_supervised(&spec).unwrap();
    let mut out = host.take_stdout().unwrap();
    host.go(b"").unwrap();
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let pid = line.trim().strip_prefix("leaf:").unwrap().parse().unwrap();
    let identity = process_identity(pid).unwrap().unwrap();
    host.cancel().unwrap();
    assert_ne!(host.wait().unwrap(), 0);
    assert_ne!(process_identity(pid).unwrap().as_ref(), Some(&identity));
}

#[cfg(unix)]
#[test]
fn losing_ownership_never_turns_a_missing_process_into_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(dir.path());
    let mut host = spawn_supervised(&spec).unwrap();
    host.cancel().unwrap();
    let pid = host.identity().pid as i32;
    // Simulate a competing reaper, only for this fixture's own direct child.
    assert_eq!(unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) }, pid);
    let err = host.wait().unwrap_err();
    assert!(polyclave_os::is_stop_unconfirmed(&err));
    assert!(polyclave_os::is_stop_unconfirmed(
        &host.try_kill_and_wait().unwrap_err()
    ));
    assert!(!spec.released.exists());
}

#[cfg(unix)]
#[test]
fn spawn_supervised_returns_stop_unconfirmed_when_wrapper_with_helper_cannot_be_reaped() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    struct KillOnDrop(Arc<Mutex<Vec<i32>>>);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            if let Ok(pids) = self.0.lock() {
                for &pid in pids.iter() {
                    let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
                }
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let sup_pid_file = dir.path().join("supervisor.pid");
    let helper_pid_file = dir.path().join("helper.pid");
    let proceed_file = dir.path().join("proceed");
    let exec_target = dir.path().join("vendor-supervisor-bin");
    std::fs::write(
        &exec_target,
        format!(
            r#"#!/bin/sh
/bin/sh -c 'trap "" TERM; printf "%s\n" "$$" > "{0}.tmp" && /bin/mv "{0}.tmp" "{0}"; while [ ! -f "{1}" ]; do :; done; printf "not-ready\n"; exec /bin/sleep 300 >/dev/null 2>&1' &
printf '%s\n' "$$" > "{2}.tmp" && /bin/mv "{2}.tmp" "{2}"
exit 0
"#,
            helper_pid_file.display(),
            proceed_file.display(),
            sup_pid_file.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&exec_target, std::fs::Permissions::from_mode(0o700)).unwrap();

    let wrapper = dir.path().join("supervisor-wrapper");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", exec_target.display()),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let mut spawn_spec = spec(dir.path());
    spawn_spec.supervisor = wrapper;

    let pids = Arc::new(Mutex::new(Vec::new()));
    let _cleanup = KillOnDrop(pids.clone());
    let reaper_pids = pids.clone();
    let sup_path = sup_pid_file.clone();
    let helper_path = helper_pid_file.clone();
    let proc_path = proceed_file.clone();
    let reaper = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let (sup_pid, helper_pid) = loop {
            if let (Ok(s), Ok(h)) = (
                std::fs::read_to_string(&sup_path),
                std::fs::read_to_string(&helper_path),
            ) {
                break (
                    s.trim().parse::<i32>().unwrap(),
                    h.trim().parse::<i32>().unwrap(),
                );
            }
            assert!(Instant::now() < deadline, "wrapper did not announce PIDs");
            std::thread::yield_now();
        };
        reaper_pids.lock().unwrap().push(helper_pid);
        let mut status = 0;
        assert_eq!(unsafe { libc::waitpid(sup_pid, &mut status, 0) }, sup_pid);
        std::fs::write(&proc_path, b"go").unwrap();
    });

    let err = spawn_supervised(&spawn_spec)
        .err()
        .expect("unconfirmed stop must error");
    reaper.join().unwrap();
    assert!(
        polyclave_os::is_stop_unconfirmed(&err),
        "expected StopUnconfirmed, got: {err}"
    );
    assert!(!spawn_spec.released.exists());
}
