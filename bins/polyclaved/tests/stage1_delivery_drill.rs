//! Stage 1 exit drill (D50 §9–10): local Tickets delivered by a real daemon
//! from a scratch repository, and the counterexamples it has to refuse.
//!
//! Tickets, control changes, approvals and restarts go through the daemon's
//! HTTP API. A Run is admitted and charged by the production `RunManager`. No
//! model is called: the accepted Worker result and the review verdict, which
//! only a vendor CLI could supply, are recorded in the ledger.

use polyclave_core::{
    mirror::MirrorManager,
    runs::{RunManager, RunRequest},
};
use polyclave_proto::{PrGateStatus, ReviewVerdict, ScmPolicy, Vendor};
use polyclave_store::{NewJobBranchPrGate, NewPrReview, Store};
use rusqlite::params;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU16, Ordering},
        Arc,
    },
    time::Duration,
};

/// Guards against a hang only; no step waits for this long when it passes.
const LIMIT: Duration = Duration::from_secs(60);

/// The daemon's port: 0 lets the system choose. A Worker sandbox only lets a
/// process connect to the ports in `POLYCLAVE_DEV_PORTS`, so use those there.
fn daemon_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let Some((first, last)) = std::env::var("POLYCLAVE_DEV_PORTS").ok().and_then(|range| {
        let (first, last) = range.split_once('-')?;
        Some((first.parse::<u16>().ok()?, last.parse::<u16>().ok()?))
    }) else {
        return 0;
    };
    (first..=last)
        .map(|_| first + NEXT.fetch_add(1, Ordering::Relaxed) % (last - first + 1))
        .find(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok())
        .expect("a free development port")
}

/// Where a sandbox refuses loopback these tests fail at once and say so. They
/// never pass without having run.
fn check_loopback(connect: impl FnOnce(SocketAddr) -> io::Result<TcpStream>) -> Result<(), String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, daemon_port()))
        .and_then(|listener| connect(listener.local_addr()?))
        .map(|_| ())
        .map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied => format!("host-only test: no loopback here: {error}"),
            _ => format!("loopback is broken: {error}"),
        })
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Daemon {
    process: Process,
    port: u16,
    token: String,
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Drill"])
        .args(["-c", "user.email=drill@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", cwd)
        .env("USERPROFILE", cwd)
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn encode(text: &str) -> String {
    text.bytes().map(|byte| format!("%{byte:02X}")).collect()
}

/// Everything a delivery leaves behind for one Ticket.
#[derive(Debug, PartialEq)]
struct Facts {
    ticket: String,
    runs_used: i64,
    runs: i64,
    merged_gates: i64,
    approvals: i64,
    completed_settlements: i64,
    cleanups: i64,
    closed_notices: i64,
    approved_notices: i64,
}

impl Facts {
    fn delivered_once() -> Self {
        Self {
            ticket: "done".into(),
            runs_used: 1,
            runs: 1,
            merged_gates: 1,
            approvals: 1,
            completed_settlements: 1,
            cleanups: 1,
            closed_notices: 1,
            approved_notices: 1,
        }
    }

    /// Charged for its Run, and nothing delivered yet.
    fn undelivered() -> Self {
        Self {
            ticket: "active".into(),
            runs_used: 1,
            runs: 1,
            merged_gates: 0,
            approvals: 0,
            completed_settlements: 0,
            cleanups: 0,
            closed_notices: 0,
            approved_notices: 0,
        }
    }
}

struct Candidate {
    ticket: String,
    gate: String,
    branch: String,
    base: String,
    head: String,
}

struct Drill {
    // Before `_root`, so that the process ends before its directory goes.
    daemon: Option<Daemon>,
    state: PathBuf,
    repo: PathBuf,
    work: PathBuf,
    bin: PathBuf,
    store: Store,
    /// The project path as the daemon spells it.
    project: String,
    hub: String,
    epoch: i64,
    _root: tempfile::TempDir,
}

impl Drill {
    /// A scratch repository with one commit on `main`, a daemon on a new state
    /// directory, and the project under external control.
    fn new() -> Self {
        if let Err(reason) = check_loopback(TcpStream::connect) {
            panic!("{reason}");
        }
        let root = tempfile::tempdir().unwrap();
        let base = polyclave_os::canonical_real_path(root.path()).unwrap();
        let [state, repo, work, bin] = ["state", "repo", "work", "bin"].map(|name| base.join(name));
        for dir in [&repo, &bin] {
            std::fs::create_dir(dir).unwrap();
        }
        // An installed vendor CLI must never start. This test binary stands in
        // for each of them: it rejects their arguments and exits.
        for name in ["codex", "claude", "agy", "dsh", "mcode"] {
            let stub = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            let exe = std::env::current_exe().unwrap();
            if std::fs::hard_link(&exe, &stub).is_err() {
                std::fs::copy(&exe, &stub).unwrap();
            }
        }
        git(&repo, &["init", "-b", "main", "--template="]);
        git(&repo, &["config", "core.autocrlf", "false"]);
        std::fs::create_dir(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "base"]);
        let (from, to) = (repo.to_str().unwrap(), work.to_str().unwrap());
        git(&base, &["clone", from, to]);

        let daemon = Self::start(&state, &bin);
        let store = Store::open(state.join("polyclave.sqlite")).unwrap();
        let mut drill = Self {
            daemon: Some(daemon),
            state,
            repo,
            work,
            bin,
            store,
            project: String::new(),
            hub: String::new(),
            epoch: 0,
            _root: root,
        };
        let hub = drill.ok(
            "POST",
            "/api/sessions",
            json!({"name": "Drill", "repo_cwd": drill.repo}),
        );
        drill.project = hub["repo_cwd"].as_str().unwrap().to_owned();
        drill.hub = hub["id"].as_str().unwrap().to_owned();
        drill.epoch = drill.control("external_hub", 1);
        drill
    }

    fn command(state: &Path, bin: &Path) -> Command {
        let mut path = vec![bin.to_path_buf()];
        path.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let mut command = Command::new(env!("CARGO_BIN_EXE_polyclaved"));
        command
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("POLYCLAVE_STATE_DIR", state)
            .env("POLYCLAVE_CACHE_DIR", state.join("cache"))
            .env("POLYCLAVE_PORT", daemon_port().to_string())
            .env("HOME", state)
            .env("USERPROFILE", state)
            .env_remove("POLYCLAVE_PRINT_TOKEN")
            .env_remove("POLYCLAVE_TOKEN");
        command
    }

    fn start(state: &Path, bin: &Path) -> Daemon {
        let mut process = Process(
            Self::command(state, bin)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let stdout = process.0.stdout.take().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(result);
        });
        // Printed once the port, the token file and the metadata are in place.
        let line = receiver
            .recv_timeout(LIMIT)
            .expect("daemon startup timed out")
            .unwrap();
        assert!(line.starts_with("http://127.0.0.1:"), "{line}");
        let metadata: Value =
            serde_json::from_slice(&std::fs::read(state.join("daemon.json")).unwrap()).unwrap();
        assert_eq!(metadata["pid"], process.0.id());
        Daemon {
            process,
            port: u16::try_from(metadata["port"].as_u64().unwrap()).unwrap(),
            token: std::fs::read_to_string(state.join("local-auth.token")).unwrap(),
        }
    }

    /// Ends the daemon, in order or by killing it, and starts a new process on
    /// the same state directory.
    fn restart(&mut self, orderly: bool) {
        let mut old = self.daemon.take().unwrap();
        let pid = old.process.0.id();
        if orderly {
            let stop = Self::command(&self.state, &self.bin)
                .arg("stop")
                .status()
                .unwrap();
            assert!(stop.success());
            assert!(old.process.0.wait().unwrap().success());
        }
        drop(old);
        let new = Self::start(&self.state, &self.bin);
        assert_ne!(new.process.0.id(), pid);
        self.daemon = Some(new);
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let daemon = self.daemon.as_ref().unwrap();
        let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, daemon.port)).unwrap();
        socket.set_read_timeout(Some(LIMIT)).unwrap();
        let body = body.map(|body| body.to_string()).unwrap_or_default();
        write!(
            socket,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            daemon.port,
            daemon.token.trim(),
            body.len(),
        )
        .unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").expect("an HTTP response");
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        let body = serde_json::from_str(body)
            .unwrap_or_else(|_| panic!("{method} {path} answered {head}: {body}"));
        (status, body)
    }

    fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, answer) = self.call(method, path, Some(body));
        assert_eq!(status, 200, "{method} {path}: {answer}");
        answer
    }

    fn get(&self, path: &str) -> Value {
        let (status, answer) = self.call("GET", path, None);
        assert_eq!(status, 200, "GET {path}: {answer}");
        answer
    }

    fn refused(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.call(method, path, body);
        assert_eq!(status, 409, "{method} {path}: {answer}");
        answer
    }

    /// Changes who controls the project and returns the new epoch.
    fn control(&self, mode: &str, expected_epoch: i64) -> i64 {
        let state = self.ok(
            "POST",
            "/api/projects/control-mode",
            json!({"repo_cwd": self.repo, "control_mode": mode, "expected_epoch": expected_epoch,
                   "controller_label": "drill"}),
        );
        assert_eq!(state["control_mode"], mode);
        assert_eq!(state["control_epoch"], expected_epoch + 1);
        expected_epoch + 1
    }

    fn wait_path(&self, epoch: i64) -> String {
        format!(
            "/api/controller/wait?repo_cwd={}&epoch={epoch}&timeout=1",
            encode(&self.project)
        )
    }

    /// The lead's scoped action: the message a Ticket is based on.
    fn message(&self, request_id: &str, scope: &Value) -> Value {
        json!({"request_id": request_id, "text": "Deliver one file", "basis_only": true,
               "ticket_scope": scope})
    }

    fn messages_path(&self) -> String {
        format!("/api/sessions/{}/messages", self.hub)
    }

    fn tickets_path(&self) -> String {
        format!("/api/sessions/{}/tickets", self.hub)
    }

    fn create_ticket(&self, title: &str) -> String {
        let scope = scope(title);
        let message = self.ok("POST", &self.messages_path(), self.message(title, &scope));
        let ticket = self.ok(
            "POST",
            &self.tickets_path(),
            ticket_request(&message, &scope),
        );
        assert_eq!(ticket["status"], "active");
        assert_eq!(ticket["used"], 0);
        ticket["id"].as_str().unwrap().to_owned()
    }

    fn run_request(&self, ticket: &str, request_id: &str) -> RunRequest {
        RunRequest {
            hub_session_id: self.hub.clone(),
            request_id: request_id.into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: self.repo.clone(),
            instructions: "Add one file".into(),
            base_branch: "main".into(),
            ticket_id: Some(ticket.into()),
            review_only: false,
        }
    }

    /// One Ticket whose verified commit on `lead/job-<n>` waits for approval.
    fn candidate(&self, n: usize) -> Candidate {
        let ticket = self.create_ticket(&format!("Job {n}"));
        let branch = format!("lead/job-{n}");

        // Production admission: it charges the Ticket and fixes the baseline.
        let mirrors = Arc::new(MirrorManager::new(&self.state).unwrap());
        let (run, new) = RunManager::new(self.store.clone(), mirrors)
            .accept(self.run_request(&ticket, &format!("run-{n}")))
            .unwrap();
        assert!(new);
        let id = run.id.clone();
        let (mirror, base): (String, String) = self
            .store
            .read(move |db| {
                Ok(db.query_row(
                    "SELECT mirror_remote,base_sha FROM runs WHERE id=?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!(base, self.main());

        // The Worker's commit reaches the mirror, then the job branch.
        git(&self.work, &["fetch", "origin", "main"]);
        git(&self.work, &["checkout", "-B", "task", &base]);
        let file = format!("pub fn job_{n}() {{}}\n");
        std::fs::write(self.work.join(format!("src/job_{n}.rs")), file).unwrap();
        git(&self.work, &["add", "."]);
        git(&self.work, &["commit", "-m", &format!("job {n}")]);
        let head = git(&self.work, &["rev-parse", "HEAD"]);
        let attempt = format!("agent/{}/a1", run.id);
        for (remote, target) in [
            (mirror.as_str(), &attempt),
            (self.repo.to_str().unwrap(), &branch),
        ] {
            git(
                &self.work,
                &["push", remote, &format!("HEAD:refs/heads/{target}")],
            );
        }
        self.record_result(&run.id, &attempt, &head);

        let gate = self
            .store
            .create_job_branch_pr_gate(
                NewJobBranchPrGate {
                    run_id: run.id,
                    ticket_id: ticket.clone(),
                    repo_slug: "local/repo".into(),
                    job_branch: branch.clone(),
                    base_branch: "main".into(),
                    base_sha: base.clone(),
                    head_sha: head.clone(),
                    touched_paths: vec!["src/**".into()],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::LocalOnly),
                None,
            )
            .unwrap()
            .id;
        self.store
            .set_pr_gate_status(&gate, PrGateStatus::Reviewing)
            .unwrap();
        self.store
            .record_pr_review(
                &gate,
                NewPrReview {
                    coverage: None,
                    reviewer_vendor: Vendor::Claude,
                    reviewer_model: "drill".into(),
                    reviewed_sha: head.clone(),
                    verdict: ReviewVerdict::Approve,
                    comments: "VERDICT: APPROVE".into(),
                    github_review_id: None,
                },
            )
            .unwrap();
        self.store
            .await_human_after_review(&gate, &head, None)
            .unwrap();
        let candidate = Candidate {
            ticket,
            gate,
            branch,
            base,
            head,
        };
        self.assert_open(&candidate);
        candidate
    }

    /// What the host stores when it accepts a Worker's verified result.
    fn record_result(&self, run: &str, branch: &str, head: &str) {
        let (run, branch, head) = (run.to_owned(), branch.to_owned(), head.to_owned());
        let worktree = self.state.join("worktrees").join(format!("{run}-a1"));
        let worktree = worktree.to_str().unwrap().to_owned();
        self.store
            .write(move |db| {
                db.execute(
                    "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                     VALUES(?1,1,?2,?3,'completed','now','now')",
                    params![run, branch, worktree],
                )?;
                let attempt = db.last_insert_rowid();
                db.execute(
                    "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,
                                       boot_epoch,mcp_token,started_at,ended_at)
                     SELECT worker_session_id,id,?2,'start','completed','authorized','drill','drill',
                            'drill-'||id,'now','now' FROM runs WHERE id=?1",
                    params![run, attempt],
                )?;
                let turn = db.last_insert_rowid();
                db.execute(
                    "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                     VALUES(?1,?2,?3,1,?4,'now')",
                    params![run, attempt, turn, json!({"sha": head, "tests": null}).to_string()],
                )?;
                db.execute(
                    "UPDATE runs SET status='done',current_attempt=1,accepted_attempt_id=?2,
                         observed_sha=?3,result_sha=?3,result_source='agent' WHERE id=?1",
                    params![run, attempt, head],
                )?;
                Ok(())
            })
            .unwrap();
    }

    fn approve_path(candidate: &Candidate) -> String {
        format!("/api/pr-gates/{}/approve", candidate.gate)
    }

    fn approval(&self, sha: &str) -> Value {
        json!({"expected_sha": sha, "hub_session_id": self.hub})
    }

    fn approve(&self, candidate: &Candidate) {
        let gate = self.ok(
            "POST",
            &Self::approve_path(candidate),
            self.approval(&candidate.head),
        );
        assert_eq!(gate["status"], "merged");
        assert_eq!(gate["merged_sha"], candidate.head.as_str());
    }

    fn gate(&self, candidate: &Candidate) -> Value {
        self.get(&format!("/api/pr-gates/{}", candidate.gate))
    }

    /// The gate waits for a person, and nothing of it has been delivered.
    fn assert_open(&self, candidate: &Candidate) {
        let gate = self.gate(candidate);
        assert_eq!(gate["status"], "awaiting_human_approval");
        assert_eq!(gate["kind"], "job_branch");
        assert_eq!(gate["base_sha"], candidate.base.as_str());
        assert_eq!(gate["head_sha"], candidate.head.as_str());
        assert_eq!(gate["merged_sha"], Value::Null);
        assert_eq!(self.facts(candidate), Facts::undelivered());
        assert_eq!(self.tip(&candidate.branch), candidate.head);
    }

    fn assert_delivered(&self, candidate: &Candidate) {
        assert_eq!(self.gate(candidate)["status"], "merged");
        assert_eq!(self.facts(candidate), Facts::delivered_once());
    }

    fn facts(&self, candidate: &Candidate) -> Facts {
        let (ticket, gate) = (candidate.ticket.clone(), candidate.gate.clone());
        self.store
            .read(move |db| {
                Ok(db.query_row(
                    "SELECT t.status, t.runs_used,
                         (SELECT count(*) FROM runs WHERE ticket_id=t.id),
                         (SELECT count(*) FROM pr_gates WHERE ticket_id=t.id AND status='merged'),
                         (SELECT COALESCE(sum(json_array_length(approval_history_json)),0)
                            FROM pr_gates WHERE ticket_id=t.id),
                         (SELECT count(*) FROM pr_gates WHERE ticket_id=t.id
                            AND json_extract(settlement_json,'$.next')='Complete'),
                         (SELECT count(*) FROM merge_branch_cleanups WHERE gate_id=?2),
                         (SELECT count(*) FROM messages WHERE source='host'
                            AND text LIKE 'Ticket '||t.id||' closed:%'),
                         (SELECT count(*) FROM messages WHERE source='host'
                            AND text LIKE 'PR gate '||?2||' approved locally:%')
                     FROM tickets t WHERE t.id=?1",
                    params![ticket, gate],
                    |r| {
                        Ok(Facts {
                            ticket: r.get(0)?,
                            runs_used: r.get(1)?,
                            runs: r.get(2)?,
                            merged_gates: r.get(3)?,
                            approvals: r.get(4)?,
                            completed_settlements: r.get(5)?,
                            cleanups: r.get(6)?,
                            closed_notices: r.get(7)?,
                            approved_notices: r.get(8)?,
                        })
                    },
                )?)
            })
            .unwrap()
    }

    /// Every row of a query as text, to compare the ledger before and after.
    fn rows(&self, sql: &'static str) -> Vec<String> {
        self.store
            .read(move |db| {
                let mut statement = db.prepare(sql)?;
                let rows = statement
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                Ok(rows)
            })
            .unwrap()
    }

    fn tip(&self, branch: &str) -> String {
        git(
            &self.repo,
            &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
        )
    }

    fn main(&self) -> String {
        self.tip("main")
    }

    /// Every move of `main`, so also one that was undone.
    fn main_moves(&self) -> String {
        git(&self.repo, &["reflog", "show", "main"])
    }

    fn lead_branches(&self) -> String {
        git(
            &self.repo,
            &[
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/heads/lead",
            ],
        )
    }
}

fn scope(title: &str) -> Value {
    json!({
        "title": title,
        "mandate": {
            "goal": "Deliver one file",
            "allowed_paths": ["src/**"],
            "forbidden_actions": [],
            "acceptance_criteria": ["merged into main"],
            "expandable_paths": ["docs/**"],
        },
        "max_runs": 2,
    })
}

fn ticket_request(message: &Value, scope: &Value) -> Value {
    let mut request = scope.clone();
    request["message_id"] = message["id"].clone();
    request
}

#[test]
fn unreachable_loopback_is_reported_as_host_only() {
    let refused = |kind: io::ErrorKind| check_loopback(|_| Err(kind.into())).unwrap_err();
    assert!(refused(io::ErrorKind::PermissionDenied).starts_with("host-only test:"));
    // Any other failure is a real one and never excused.
    assert!(!refused(io::ErrorKind::ConnectionRefused).contains("host-only"));
}

#[test]
fn five_consecutive_local_tickets_deliver_without_manual_merge() {
    let drill = Drill::new();
    let base = drill.main();
    let mut delivered: Vec<Candidate> = Vec::new();
    for n in 1..=5 {
        let candidate = drill.candidate(n);
        // Open work closes nothing early and reopens nothing.
        for earlier in &delivered {
            drill.assert_delivered(earlier);
        }
        assert_eq!(drill.main(), candidate.base);
        drill.approve(&candidate);
        assert_eq!(drill.main(), candidate.head);
        drill.assert_delivered(&candidate);
        delivered.push(candidate);
    }

    let heads: Vec<_> = delivered.iter().map(|c| c.head.as_str()).collect();
    let range = format!("{base}..main");
    let landed = git(&drill.repo, &["rev-list", "--reverse", &range]);
    assert_eq!(landed.lines().collect::<Vec<_>>(), heads);
    // One move of `main` for each delivery, after the first commit.
    assert_eq!(drill.main_moves().lines().count(), 6);
    // The checkout followed `main` and is clean.
    assert_eq!(git(&drill.repo, &["status", "--porcelain"]), "");
    assert!(drill.repo.join("src/job_5.rs").is_file());

    for candidate in &delivered {
        drill.assert_delivered(candidate);
    }
    let tickets = drill.get("/api/tickets");
    let tickets = tickets.as_array().unwrap();
    assert_eq!(tickets.len(), 5);
    assert!(tickets.iter().all(|t| t["status"] == "done"), "{tickets:?}");
    assert!(drill.store.pending_gate_settlements().unwrap().is_empty());
    // The merged job branches are gone.
    assert_eq!(drill.lead_branches(), "");
}

#[test]
fn revocation_and_epoch_mismatch_refuse_stale_controller() {
    let drill = Drill::new();
    let ticket = drill.create_ticket("Scope");
    let expand_path = format!("/api/tickets/{ticket}/expand-scope");
    let expand = |file: &str, epoch: i64| json!({"paths": [file], "reason": "drill", "expected_epoch": epoch});
    let ack = |epoch: i64, cursor: i64| json!({"repo_cwd": drill.project, "epoch": epoch, "cursor": cursor});
    let ledger = || {
        drill.rows(
            "SELECT mandate_json||status||updated_at FROM tickets
             UNION ALL SELECT repo_cwd||seq||updated_at FROM lead_positions
             UNION ALL SELECT repo_cwd||control_mode||control_epoch||updated_at FROM project_control_state
             UNION ALL SELECT 'ticket rows '||count(*) FROM change_log WHERE topic='ticket'",
        )
    };

    // At its own epoch the controller may do all three.
    let old = drill.epoch;
    let expanded = drill.ok("POST", &expand_path, expand("docs/one.md", old));
    assert_eq!(expanded["added_paths"], json!(["docs/one.md"]));
    let cursor = drill.get(&drill.wait_path(old))["cursor"].as_i64().unwrap();
    drill.ok("POST", "/api/controller/ack", ack(old, cursor));

    // A second takeover, then the return of control to the internal Hub.
    let mut current = old;
    for mode in ["external_hub", "internal_hub"] {
        let stale = current;
        current = drill.control(mode, stale);
        let before = ledger();
        // A cursor that would be accepted from the controller, so that only
        // the epoch can be the reason.
        for (method, path, body) in [
            (
                "POST",
                expand_path.clone(),
                Some(expand("docs/two.md", stale)),
            ),
            ("GET", drill.wait_path(stale), None),
            ("POST", "/api/controller/ack".into(), Some(ack(stale, 0))),
            (
                "POST",
                "/api/projects/control-mode".into(),
                Some(
                    json!({"repo_cwd": drill.project, "control_mode": "external_hub",
                            "expected_epoch": stale}),
                ),
            ),
        ] {
            drill.refused(method, &path, body);
            assert_eq!(ledger(), before, "{mode}: {method} {path}");
        }
        if mode == "external_hub" {
            drill.get(&drill.wait_path(current));
            drill.ok("POST", "/api/controller/ack", ack(current, cursor));
        }
    }
    // Even the right epoch waits for nothing without external control.
    drill.refused("GET", &drill.wait_path(current), None);
    drill.refused("POST", "/api/controller/ack", Some(ack(current, cursor)));
}

#[test]
fn duplicate_request_id_is_idempotent_and_payload_mismatch_refuses() {
    let drill = Drill::new();

    // A Ticket's key is its basis message, and that message's is `request_id`.
    let first = scope("First");
    let other = scope("Other");
    let request = drill.message("ticket-key", &first);
    let message = drill.ok("POST", &drill.messages_path(), request.clone());
    let again = drill.ok("POST", &drill.messages_path(), request);
    assert_eq!(again["id"], message["id"]);
    let ticket = drill.ok(
        "POST",
        &drill.tickets_path(),
        ticket_request(&message, &first),
    );
    let again = drill.ok(
        "POST",
        &drill.tickets_path(),
        ticket_request(&again, &first),
    );
    assert_eq!(again, ticket);

    let tickets = || drill.rows("SELECT id||title||mandate_json||max_runs FROM tickets");
    let messages = || drill.rows("SELECT id||text||COALESCE(metadata_json,'') FROM messages");
    let (saved_tickets, saved_messages) = (tickets(), messages());
    assert_eq!((saved_tickets.len(), saved_messages.len()), (1, 1));
    let changed = drill.message("ticket-key", &other);
    drill.refused("POST", &drill.messages_path(), Some(changed));
    let changed = ticket_request(&message, &other);
    drill.refused("POST", &drill.tickets_path(), Some(changed));
    assert_eq!((tickets(), messages()), (saved_tickets, saved_messages));

    // The same for a Run, which is charged when it is admitted. Its Worker is
    // the stub, so its status may change; its identity and price may not.
    let ticket = ticket["id"].as_str().unwrap();
    let request = json!({
        "hub_session_id": drill.hub,
        "request_id": "run-key",
        "vendor": "codex",
        "repo_cwd": drill.repo,
        "instructions": "Add one file",
        "base_branch": "main",
        "ticket_id": ticket,
    });
    let runs = || {
        drill.rows(
            "SELECT r.id||r.request_id||r.instructions||r.base_branch||r.base_sha||t.runs_used
             FROM runs r JOIN tickets t ON t.id=r.ticket_id",
        )
    };
    let run = drill.ok("POST", "/api/runs", request.clone());
    let saved = runs();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].ends_with('1'), "charged once: {saved:?}");
    let again = drill.ok("POST", "/api/runs", request.clone());
    assert_eq!(again["id"], run["id"]);
    assert_eq!(runs(), saved);
    for (field, value) in [
        ("instructions", "Add another file"),
        ("base_branch", "other"),
        ("vendor", "claude"),
    ] {
        let mut changed = request.clone();
        changed[field] = json!(value);
        drill.refused("POST", "/api/runs", Some(changed));
        assert_eq!(runs(), saved, "{field}");
    }
}

#[test]
fn target_branch_moved_and_stale_sha_approval_are_refused() {
    let drill = Drill::new();
    let candidate = drill.candidate(1);
    let path = Drill::approve_path(&candidate);
    let moves = drill.main_moves();

    // An older commit of the project, and one that does not exist.
    for sha in [candidate.base.clone(), "0".repeat(40)] {
        let answer = drill.refused("POST", &path, Some(drill.approval(&sha)));
        assert_eq!(answer["code"], "stale_candidate");
        assert_eq!(drill.main_moves(), moves);
        drill.assert_open(&candidate);
    }

    // Somebody else's commit lands on `main` after the gate was opened.
    std::fs::write(drill.repo.join("src/hand.rs"), "pub fn hand() {}\n").unwrap();
    git(&drill.repo, &["add", "."]);
    git(&drill.repo, &["commit", "-m", "out of band"]);
    let (moved, moves) = (drill.main(), drill.main_moves());
    assert_ne!(moved, candidate.base);
    // Twice: a refusal leaves nothing behind that lets the next one through.
    for _ in 0..2 {
        drill.refused("POST", &path, Some(drill.approval(&candidate.head)));
        assert_eq!(drill.main(), moved);
        assert_eq!(drill.main_moves(), moves);
        drill.assert_open(&candidate);
    }
    assert!(drill.store.pending_gate_settlements().unwrap().is_empty());
    assert_eq!(git(&drill.repo, &["status", "--porcelain"]), "");
}

#[test]
fn daemon_restart_recovers_state_without_duplicate_settlement() {
    let mut drill = Drill::new();
    let settled = drill.candidate(1);
    drill.approve(&settled);
    let open = drill.candidate(2);
    let moves = drill.main_moves();

    // An orderly stop, then a crash: each new process finds the same state.
    for orderly in [true, false] {
        drill.restart(orderly);
        drill.assert_delivered(&settled);
        drill.assert_open(&open);
        // Approving the merged gate again reports it and does nothing.
        drill.approve(&settled);
        drill.assert_delivered(&settled);
        assert_eq!(drill.main_moves(), moves, "orderly: {orderly}");
    }

    // The gate from before the restarts still delivers, once.
    drill.approve(&open);
    assert_eq!(drill.main(), open.head);
    let moves = drill.main_moves();
    drill.restart(true);
    for candidate in [&settled, &open] {
        drill.approve(candidate);
        drill.assert_delivered(candidate);
    }
    // In particular `main` did not go back to the first delivery.
    assert_eq!(drill.main(), open.head);
    assert_eq!(drill.main_moves(), moves);
}
