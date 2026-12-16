//! The fake `mmx` fixture is a pair of POSIX shell scripts, so this target runs
//! on Unix only.
#![cfg(unix)]

use polyclave_adapters::{run_text, MmxError, MmxMessage, MmxTextRequest, MmxUsage};
use polyclave_os::{kill_process_tree, process_identity};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn fake_mmx_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("mmx")
        .join("mmx")
}

fn read_pid(path: &Path) -> u32 {
    std::fs::read_to_string(path)
        .expect("helper pid file should exist")
        .trim()
        .parse()
        .expect("helper pid should be u32")
}

struct HelperCleanup(PathBuf);

impl Drop for HelperCleanup {
    fn drop(&mut self) {
        if let Ok(raw) = std::fs::read_to_string(&self.0) {
            if let Ok(pid) = raw.trim().parse::<u32>() {
                if let Ok(Some(id)) = process_identity(pid) {
                    let _ = kill_process_tree(&id);
                }
            }
        }
    }
}

fn base_request(dir: &Path, mode: &str) -> MmxTextRequest {
    let mut req = MmxTextRequest::new(
        fake_mmx_path(),
        "MiniMax-M4",
        vec![MmxMessage::user("reply with ok")],
    );
    req.max_tokens = 16;
    req.timeout = Duration::from_secs(10);
    req.env = vec![
        ("FAKE_MMX_MODE".into(), mode.into()),
        (
            "FAKE_MMX_HELPER_PID_FILE".into(),
            dir.join("helper.pid").into_os_string(),
        ),
    ];
    req
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(Instant::now() < deadline, "timed out waiting for {path:?}");
        std::thread::yield_now();
    }
}

fn assert_helper_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Ok(Some(_)) = process_identity(pid) {
        assert!(
            Instant::now() < deadline,
            "helper child {pid} survived process group kill"
        );
        std::thread::yield_now();
    }
}

#[test]
fn normal_reply_checks_receipt_and_flags() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = HelperCleanup(dir.path().join("helper.pid"));
    let args_file = dir.path().join("args.txt");
    let stdin_file = dir.path().join("stdin.json");

    let mut req = base_request(dir.path(), "normal");
    req.env
        .push(("FAKE_MMX_ARGS_FILE".into(), args_file.clone().into()));
    req.env
        .push(("FAKE_MMX_STDIN_FILE".into(), stdin_file.clone().into()));

    let reply = run_text(&req).expect("normal reply should succeed");
    assert_eq!(reply.text, "ok");
    assert_eq!(reply.requested_model, "MiniMax-M4");
    assert_eq!(reply.response_model, "MiniMax-M4");
    assert_eq!(reply.stop_reason, "end_turn");
    assert_eq!(
        reply.usage,
        MmxUsage {
            input_tokens: 12,
            output_tokens: 3,
            cache_creation_input_tokens: None,
            cache_read_input_tokens: None,
        }
    );

    let args = std::fs::read_to_string(args_file).unwrap();
    let argv: Vec<&str> = args.lines().collect();
    assert_eq!(
        argv,
        vec![
            "text",
            "chat",
            "--model",
            "MiniMax-M4",
            "--messages-file",
            "-",
            "--max-tokens",
            "16",
            "--output",
            "json",
            "--non-interactive",
            "--no-color",
            "--timeout",
            "10",
            "--region",
            "cn",
        ]
    );

    let stdin_json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(stdin_file).unwrap()).unwrap();
    assert_eq!(
        stdin_json,
        serde_json::json!([{ "role": "user", "content": "reply with ok" }])
    );
}

#[test]
fn model_mismatch_errors_on_exit_zero() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = HelperCleanup(dir.path().join("helper.pid"));
    let req = base_request(dir.path(), "model_mismatch");
    let err = run_text(&req).expect_err("model mismatch must fail");
    match err {
        MmxError::ModelMismatch { requested, actual } => {
            assert_eq!(requested, "MiniMax-M4");
            assert_eq!(actual, "MiniMax-M3.1-Flash");
        }
        other => panic!("expected ModelMismatch, got {other:?}"),
    }
}

#[test]
fn truncated_errors_on_exit_zero() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = HelperCleanup(dir.path().join("helper.pid"));
    let req = base_request(dir.path(), "truncated");
    let err = run_text(&req).expect_err("truncated reply must fail");
    assert!(
        matches!(err, MmxError::Truncated(ref r) if r == "max_tokens"),
        "expected Truncated, got {err:?}"
    );
}

#[test]
fn tool_request_errors_on_exit_zero() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = HelperCleanup(dir.path().join("helper.pid"));
    let req = base_request(dir.path(), "tool_request");
    let err = run_text(&req).expect_err("tool request must fail");
    assert!(
        matches!(err, MmxError::ToolRequest),
        "expected ToolRequest, got {err:?}"
    );
}

#[test]
fn non_json_errors_as_bad_output() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = HelperCleanup(dir.path().join("helper.pid"));
    let req = base_request(dir.path(), "non_json");
    let err = run_text(&req).expect_err("non-JSON stdout must fail");
    assert!(
        matches!(err, MmxError::BadOutput(_)),
        "expected BadOutput, got {err:?}"
    );
}

#[test]
fn exit_3_maps_to_auth() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = HelperCleanup(dir.path().join("helper.pid"));
    let req = base_request(dir.path(), "exit_3");
    let err = run_text(&req).expect_err("exit 3 must fail");
    assert!(matches!(err, MmxError::Auth), "expected Auth, got {err:?}");
}

#[test]
fn exit_4_maps_to_quota_with_429_note() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = HelperCleanup(dir.path().join("helper.pid"));
    let req = base_request(dir.path(), "exit_4");
    let err = run_text(&req).expect_err("exit 4 must fail");
    assert!(
        matches!(err, MmxError::Quota),
        "expected Quota, got {err:?}"
    );
    let msg = err.to_string();
    assert!(msg.contains("429"), "unexpected quota message: {msg}");
    assert!(
        msg.contains("rate limit"),
        "unexpected quota message: {msg}"
    );
    assert!(
        msg.contains("exhausted plan"),
        "unexpected quota message: {msg}"
    );
}

#[test]
fn host_timeout_kills_process_group_and_reaps_helper() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("helper.pid");
    let ready_file = dir.path().join("ready");
    let mut req = base_request(dir.path(), "hang");
    req.timeout = Duration::from_millis(80);
    req.env
        .push(("FAKE_MMX_READY_FILE".into(), ready_file.clone().into()));

    let err = run_text(&req).expect_err("host timeout must fail");
    assert!(
        matches!(err, MmxError::Timeout(_)),
        "expected Timeout, got {err:?}"
    );
    if pid_file.exists() {
        let helper_pid = read_pid(&pid_file);
        assert_helper_gone(helper_pid);
    }
}

#[test]
fn cancel_kills_process_group_and_reaps_helper() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("helper.pid");
    let ready_file = dir.path().join("ready");
    let cancel = Arc::new(AtomicBool::new(false));

    let mut req = base_request(dir.path(), "hang");
    req.timeout = Duration::from_secs(30);
    req.cancel = Some(Arc::clone(&cancel));
    req.env
        .push(("FAKE_MMX_READY_FILE".into(), ready_file.clone().into()));

    let handle = std::thread::spawn(move || run_text(&req));
    wait_for_file(&ready_file);
    let helper_pid = read_pid(&pid_file);
    assert!(
        process_identity(helper_pid).unwrap().is_some(),
        "helper child {helper_pid} should be alive before cancel"
    );

    cancel.store(true, Ordering::Release);
    let err = handle
        .join()
        .expect("runner thread should not panic")
        .expect_err("cancelled run must fail");
    assert!(
        matches!(err, MmxError::Cancelled),
        "expected Cancelled, got {err:?}"
    );
    assert_helper_gone(helper_pid);
}

#[test]
fn bare_command_name_is_rejected_without_path_lookup() {
    let req = MmxTextRequest::new("mmx", "MiniMax-M4", vec![MmxMessage::user("hi")]);
    let err = run_text(&req).expect_err("bare command name must be rejected");
    assert!(
        matches!(err, MmxError::Usage(_)),
        "expected Usage, got {err:?}"
    );
}

fn resolve_real_mmx_binary() -> PathBuf {
    if let Some(override_bin) = std::env::var_os("POLYCLAVE_REAL_MMX_BIN") {
        if !override_bin.is_empty() {
            let path = PathBuf::from(override_bin);
            assert!(
                path.is_file(),
                "POLYCLAVE_REAL_MMX_BIN does not point to a file: {path:?}"
            );
            return path;
        }
    }

    let bin_name = format!("mmx{}", std::env::consts::EXE_SUFFIX);
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&bin_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    panic!("could not locate real mmx binary: set POLYCLAVE_REAL_MMX_BIN or ensure mmx is in PATH");
}

#[test]
#[ignore = "opt-in real mmx acceptance check; requires POLYCLAVE_REAL_MMX=1"]
fn real_mmx_acceptance_check() {
    if std::env::var("POLYCLAVE_REAL_MMX").as_deref() != Ok("1") {
        eprintln!("skipping real_mmx_acceptance_check: set POLYCLAVE_REAL_MMX=1 to run");
        return;
    }

    let binary = resolve_real_mmx_binary();
    let mut req = MmxTextRequest::new(
        binary,
        "MiniMax-M4",
        vec![MmxMessage::user("Reply with the single word ok.")],
    );
    req.max_tokens = 256;

    let reply = run_text(&req).expect("real mmx request should succeed");
    assert!(
        !reply.text.trim().is_empty(),
        "real mmx reply text should not be empty"
    );
    println!(
        "requested_model={} response_model={} usage={:?}",
        reply.requested_model, reply.response_model, reply.usage
    );
}
