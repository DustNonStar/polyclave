//! Tests for group-safe single-process termination (`stop_single_process`).

#[cfg(unix)]
#[test]
fn stop_single_process_ends_only_the_child_in_a_shared_process_group() {
    use polyclave_os::{process_identity, stop_single_process};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let child_pid_file = dir.path().join("child.pid");
    let parent_done_file = dir.path().join("parent.done");

    let script = r#"
/bin/sleep 60 &
child_pid=$!
printf '%s\n' "$child_pid" > "$1.tmp" && mv "$1.tmp" "$1"
wait "$child_pid"
rc=$?
printf '%s\n' "$rc" > "$2.tmp" && mv "$2.tmp" "$2"
exit 0
"#;
    let mut parent = Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("_")
        .arg(&child_pid_file)
        .arg(&parent_done_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while !child_pid_file.exists() {
        assert!(Instant::now() < deadline, "child did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
    let child_pid: u32 = std::fs::read_to_string(&child_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let identity = process_identity(child_pid)
        .unwrap()
        .expect("child should be alive");

    assert!(stop_single_process(&identity, None).unwrap());

    let status = parent.wait().unwrap();
    assert!(
        status.success(),
        "parent in same process group should survive and exit 0, got {status}"
    );
    let child_rc = std::fs::read_to_string(&parent_done_file).unwrap();
    assert_ne!(child_rc.trim(), "0", "child should have exited non-zero");
}
