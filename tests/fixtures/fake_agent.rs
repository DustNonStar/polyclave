//! Offline Worker executable; it is never selected by the daemon.
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    process::Command,
    time::{Duration, Instant},
};

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args
        .first()
        .is_some_and(|s| polyclave_os::is_supervisor_argument(s))
    {
        std::process::exit(polyclave_os::supervisor_exec_entry(&args[1..]).unwrap_or(125));
    }
    std::process::exit(worker(&args));
}

fn worker(args: &[OsString]) -> i32 {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    if std::env::vars_os().any(|(k, _)| {
        let k = k.to_string_lossy().to_ascii_uppercase();
        k == "GH_TOKEN"
            || k == "GITHUB_TOKEN"
            // POLYCLAVE_TURN_SCOPE is an internal turn marker, carries no credential,
            // and is set on every process of one turn so the host can kill a setsid again.
            || (k.starts_with("POLYCLAVE_")
                && k != "POLYCLAVE_MCP_TOKEN"
                && k != "POLYCLAVE_TURN_SCOPE")
    }) {
        return 30;
    }
    let key = std::env::var("POLYCLAVE_MCP_TOKEN").unwrap();
    println!(
        "{}",
        json!({"type":"thread.started","thread_id":"fixture-thread"})
    );
    // A CLI accidentally printing its own turn credential must not reach SSE.
    println!(
        "{}",
        json!({"type":"item.completed","item":{"type":"agent_message","text":key}})
    );
    // A revision Attempt starts from the previous Attempt's verified commit, so
    // that commit's files are already in the checkout. The change number
    // continues from them instead of colliding with an existing file.
    let delivered = std::fs::read_dir(".")
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    e.file_name()
                        .to_str()?
                        .strip_prefix("result-")?
                        .strip_suffix(".txt")?
                        .parse::<u32>()
                        .ok()
                })
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let n = std::fs::read_to_string(".fixture-turn")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
        .max(delivered)
        + 1;
    std::fs::write(".fixture-turn", n.to_string()).unwrap();
    if let Some(address) = field(&input, "Fixture barrier: ") {
        let address: SocketAddr = address.parse().unwrap();
        assert!(address.ip().is_loopback());
        let mut s = connect_loopback(address);
        s.write_all(b"started\n").unwrap();
        let _ = s.read_exact(&mut [0]);
    }
    let run = field(&input, "Run: ").unwrap();
    let branch = field(&input, "Attempt branch: ").unwrap();
    if input.contains("Fixture: no result") {
        std::fs::write(".fixture-no-result", b"yes").unwrap();
    }
    if std::path::Path::new(".fixture-no-result").exists()
        || (n == 1 && input.contains("Fixture: first turn asks for correction"))
    {
        return 0;
    }
    let raw = args
        .iter()
        .filter_map(|s| s.to_str())
        .find_map(|s| s.strip_prefix("mcp_servers.host.url="))
        .unwrap();
    let url: String = serde_json::from_str(raw).unwrap();
    if input.contains("Fixture: discuss receipt") {
        assert!(input.contains("Discussion only"));
        assert!(!input.contains("Use the host commit_and_stage"));
        let progress = rpc(
            &url,
            &key,
            "report_progress",
            json!({"text":"Discussing docs"}),
        );
        assert_eq!(progress["result"]["isError"], false);
        let replay = rpc(
            &url,
            &key,
            "submit_result",
            json!({
                "run_id":run, "branch":branch, "sha":git(&["rev-parse", "HEAD"]), "complete":true
            }),
        );
        assert_eq!(replay["result"]["isError"], true);
        assert_eq!(
            replay["result"]["structuredContent"]["outcome"],
            "completion_changed"
        );
        return 0;
    }
    if input.contains("Fixture: redeliver receipt") {
        assert_eq!(n, 1, "a fresh worktree must start at the Run baseline");
        assert!(args.iter().any(|a| a == "resume"));
        assert!(args.iter().any(|a| a == "fixture-thread"));
    }
    if input.contains("Fixture: review only report") {
        let report = field(&input, "Fixture report: ")
            .map(|s| s.replace("\\n", "\n"))
            .unwrap_or_else(|| {
                "Reviewed diff; callers and bounds look sound, one minor nit.\nVERDICT: APPROVE WITH NITS".to_owned()
            });
        let receipt = json!({
            "run_id": run,
            "branch": branch,
            "complete": true,
            "report": report,
        });
        let response = rpc(&url, &key, "submit_result", receipt);
        assert!(
            matches!(response["result"]["isError"].as_bool(), Some(false)),
            "{response}"
        );
        return 0;
    }
    if input.contains("Fixture: report blocked") {
        let response = rpc(
            &url,
            &key,
            "report_blocked",
            json!({"reason":"fixture conflict"}),
        );
        assert_eq!(response["result"]["isError"], false);
        if !input.contains("Fixture: submit after blocked") {
            return 0;
        }
    }
    let sha = commit(run, n);
    push(branch);
    if input.contains("Fixture: no receipt") {
        return 0;
    }
    let mut receipt = json!({"run_id":run,"branch":branch,"sha":sha});
    if let Some(complete) = field(&input, "Fixture complete: ") {
        receipt["complete"] = json!(complete.parse::<bool>().unwrap());
    }
    let response = rpc(&url, &key, "submit_result", receipt);
    assert!(matches!(
        response["result"]["isError"].as_bool(),
        Some(false)
    ));
    if input.contains("Fixture: move tip after receipt") {
        commit(run, n + 1);
        push(branch);
    }
    if input.contains("Fixture: stdout burst before exit") {
        for _ in 0..280 {
            println!(
                "{}",
                json!({"type":"item.completed","item":{"type":"agent_message","text":"burst"}})
            );
        }
    }
    if input.contains("Fixture: nonzero after receipt") {
        19
    } else {
        0
    }
}

fn field<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    text.lines().find_map(|s| s.strip_prefix(label))
}

fn git(args: &[&str]) -> String {
    let result = Command::new("git").args(args).output().unwrap();
    if !result.status.success() {
        std::process::exit(31);
    }
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}
fn commit(run: &str, n: u32) -> String {
    let file = format!("result-{n}.txt");
    std::fs::write(&file, n.to_string()).unwrap();
    git(&["add", &file]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "commit.gpgSign=false",
        "commit",
        "-m",
        "fixture Worker change",
        "--trailer",
        &format!("Run-Id: {run}"),
    ]);
    git(&["rev-parse", "HEAD"])
}
fn push(branch: &str) {
    let r = format!("refs/heads/{branch}");
    git(&["push", "polyclave-staging", &format!("{r}:{r}")]);
}
/// Connects to a local test listener with a bounded retry on transient loopback
/// errors (`TimedOut` / Windows `WSAETIMEDOUT` 10060, `ConnectionRefused`,
/// `ConnectionReset`, `Interrupted`) that occur on `windows-latest` under
/// parallel test load when the host listener has just bound or its accept queue
/// is momentarily contended.
fn connect_loopback(addr: SocketAddr) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return TcpStream::connect(addr).unwrap();
        }
        let timeout = remaining.min(Duration::from_secs(2));
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return stream,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::ConnectionRefused
                        | std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::Interrupted
                ) && Instant::now() < deadline =>
            {
                std::thread::yield_now();
            }
            Err(err) => panic!("loopback connect to {addr} failed: {err}"),
        }
    }
}

fn rpc(url: &str, key: &str, name: &str, data: Value) -> Value {
    let (address, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let addr: SocketAddr = address.parse().unwrap();
    assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
    let mut s = connect_loopback(addr);
    let body=json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":data}}).to_string();
    write!(s,"POST /{path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    let mut response = String::new();
    s.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.starts_with("HTTP/1.1 200"));
    serde_json::from_str(body).unwrap()
}
