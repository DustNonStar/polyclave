//! Per-invocation files and launch policy for non-ACP, one-shot CLIs.
use super::*;
use std::{
    ffi::OsString,
    io::{self, BufRead},
    sync::mpsc,
    time::Instant,
};

pub(super) fn supervisor() -> HubResult<PathBuf> {
    let exe = std::env::current_exe().map_err(|_| Error::NotStarted)?;
    // The unit-test harness replaces main. Use the real sibling daemon built by
    // cargo test -p polyclaved (which also builds the integration test targets).
    #[cfg(test)]
    let exe = exe
        .ancestors()
        .find(|p| p.ends_with("deps") || p.ends_with("build"))
        .and_then(FsPath::parent)
        .ok_or(Error::NotStarted)?
        .join(format!("polyclaved{}", std::env::consts::EXE_SUFFIX));
    Ok(exe)
}

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn create(home: &FsPath) -> HubResult<Self> {
        let path = home.join(format!(".review-tmp-{}", uuid::Uuid::new_v4()));
        polyclave_os::create_private_dir(&path).map_err(|_| Error::NotStarted)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Only this invocation's fresh directory, never the persistent login.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn environment(
    vendor: Vendor,
    home: &FsPath,
    scratch: &FsPath,
) -> HubResult<Vec<(OsString, OsString)>> {
    // Use the same platform, path and proxy allowlist as Worker launches, but
    // never their MCP credential, tool ports or writable workspace settings.
    let mut env = polyclave_adapters::base_environment();
    env.retain(|(key, _)| key != "TMP" && key != "TEMP" && key != "TMPDIR");
    for key in ["TMP", "TEMP", "TMPDIR"] {
        env.push((key.into(), scratch.as_os_str().to_owned()));
    }
    let home = home.as_os_str().to_owned();
    match vendor {
        Vendor::Codex => env.push(("CODEX_HOME".into(), home)),
        Vendor::Claude => {
            env.push(("CLAUDE_CONFIG_DIR".into(), home));
            env.push((
                "CLAUDE_SECURESTORAGE_CONFIG_DIR".into(),
                polyclave_adapters::claude_secure_storage_dir(),
            ));
            env.push(("CLAUDE_CODE_TMPDIR".into(), scratch.as_os_str().to_owned()));
            env.extend(polyclave_adapters::claude_auth_environment());
        }
        Vendor::Dsh => {
            env.push(("DSH_HOME".into(), home));
            env.push(("DSH_PERMISSION_MODE".into(), "read-only".into()));
        }
        _ => return Err(Error::Profile),
    }
    Ok(env)
}

pub(super) struct Review {
    pub vendor: Vendor,
    pub prompt: String,
    pub events: broadcast::Sender<ProviderEvent>,
    pub scratch: Scratch,
    pub overlay: Option<PathBuf>,
}

impl Drop for Review {
    fn drop(&mut self) {
        if let Some(path) = &self.overlay {
            let _ = std::fs::remove_file(path);
        }
    }
}

// spawn_blocking outlives a dropped future. Keep the pipes, supervisor and
// files together on that worker. A cancellation requests stop, not approval.
struct CancelOnDrop {
    stop: mpsc::Sender<()>,
    done: mpsc::Receiver<()>,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.stop.send(()).is_err() {
            return;
        }
        // Give the OS wrapper's two-second TERM/KILL guard time to acknowledge
        // shutdown. A stuck wait still owns *its own* scratch and pumps below.
        let wait = || self.done.recv_timeout(Duration::from_secs(4));
        let received = if tokio::runtime::Handle::try_current().is_ok_and(|runtime| {
            runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread
        }) {
            tokio::task::block_in_place(wait)
        } else {
            wait()
        };
        if received.is_err() {
            eprintln!("one-shot review shutdown unconfirmed; retaining invocation");
        }
    }
}

impl Review {
    pub(super) async fn run(
        self,
        timeout: Duration,
        prepare: impl FnOnce(&Scratch) -> HubResult<polyclave_os::SpawnSpec> + Send + 'static,
    ) -> HubResult<HubReply> {
        let deadline = Instant::now() + timeout;
        let (stop, cancelled) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let _guard = CancelOnDrop { stop, done };
        spawn_blocking(move || {
            let result =
                prepare(&self.scratch).and_then(|spec| self.execute(&spec, deadline, &cancelled));
            drop(self);
            let _ = finished.send(());
            result
        })
        .await
        .map_err(|_| Error::Transport)?
    }

    fn execute(
        &self,
        spec: &polyclave_os::SpawnSpec,
        deadline: Instant,
        cancelled: &mpsc::Receiver<()>,
    ) -> HubResult<HubReply> {
        check_start(deadline, cancelled)?;
        let mut child = polyclave_os::spawn_supervised(spec).map_err(|_| Error::NotStarted)?;
        let stdout = child.take_stdout().ok_or(Error::NotStarted)?;
        let mut stderr = child.take_stderr().ok_or(Error::NotStarted)?;
        std::thread::scope(|scope| {
            // The wrapper receives the full frame before starting the CLI.
            // Its dedicated input pump writes concurrently with both drains.
            let reader = scope.spawn(|| self.read_output(stdout));
            let drain = scope.spawn(move || io::copy(&mut stderr, &mut io::sink()));
            let start = check_start(deadline, cancelled).and_then(|_| {
                child
                    .go(self.prompt.as_bytes())
                    .map_err(|_| Error::NotStarted)
            });
            settle(
                start,
                deadline,
                cancelled,
                |stop| {
                    if stop {
                        let _ = child.cancel();
                    }
                    child.try_wait()
                },
                || reader.is_finished() && drain.is_finished(),
            )?;
            drain
                .join()
                .map_err(|_| Error::Transport)?
                .map_err(|_| Error::Transport)?;
            let reply = reader.join().map_err(|_| Error::Transport)??;
            let _ = self.events.send(ProviderEvent::Finished);
            Ok(reply)
        })
    }

    fn read_output(&self, stdout: impl BufRead) -> HubResult<HubReply> {
        let vendor = self.vendor;
        let events = &self.events;
        let mut text = String::new();
        let mut reasoning = String::new();
        let mut saw_error = false;
        let mut saw_final_success = false;
        for line in stdout.lines() {
            let line = line.map_err(|_| Error::Transport)?;
            let dsh_final_text = (vendor == Vendor::Dsh)
                .then(|| serde_json::from_str::<Value>(&line).ok())
                .flatten()
                .filter(|v| v["type"] == "final")
                .and_then(|v| v["text"].as_str().map(str::to_owned));
            let ev = match vendor {
                Vendor::Codex => polyclave_adapters::parse_codex(&line),
                Vendor::Claude => polyclave_adapters::parse_claude(&line),
                Vendor::Dsh => polyclave_adapters::parse_dsh(&line),
                _ => None,
            };
            if let Some(ev) = ev {
                match ev {
                    AgentEvent::TextDelta { text: t } => {
                        text.push_str(&t);
                        let _ = events.send(ProviderEvent::Text(t));
                    }
                    AgentEvent::ReasoningDelta { text: r } => {
                        reasoning.push_str(&r);
                        let _ = events.send(ProviderEvent::Reasoning(r));
                    }
                    AgentEvent::Finished { success: true } => {
                        saw_final_success = true;
                        if text.is_empty() {
                            if let Some(fallback) = dsh_final_text.filter(|s| !s.trim().is_empty())
                            {
                                text.push_str(&fallback);
                                let _ = events.send(ProviderEvent::Text(fallback));
                            }
                        }
                    }
                    AgentEvent::Finished { success: false } => {
                        saw_error = true;
                    }
                    AgentEvent::Session { .. } => {}
                }
            }
        }
        if saw_error || (vendor == Vendor::Dsh && !saw_final_success) {
            return Err(Error::Transport);
        }
        Ok(HubReply {
            text,
            reasoning,
            ..Default::default()
        })
    }
}

fn check_start(deadline: Instant, cancelled: &mpsc::Receiver<()>) -> HubResult<()> {
    if !matches!(cancelled.try_recv(), Err(mpsc::TryRecvError::Empty)) {
        Err(Error::CancelledBeforeStart)
    } else if Instant::now() >= deadline {
        Err(Error::Transport)
    } else {
        Ok(())
    }
}

// Neither stdout EOF nor a successful cancel request is an exit receipt. Only
// this invocation waits on an uncertain stop; no global lock or re-dispatch.
fn settle(
    mut outcome: HubResult<()>,
    deadline: Instant,
    cancelled: &mpsc::Receiver<()>,
    mut poll: impl FnMut(bool) -> io::Result<Option<i32>>,
    drained: impl Fn() -> bool,
) -> HubResult<()> {
    let mut exited = false;
    let mut requested_stop = false;
    let mut unconfirmed = false;
    loop {
        if outcome.is_ok() && Instant::now() >= deadline {
            outcome = Err(Error::Transport);
        }
        if !exited {
            let stop = outcome.is_err() && !requested_stop;
            requested_stop |= stop;
            match poll(stop) {
                Ok(Some(code)) => {
                    exited = true;
                    if code != 0 && outcome.is_ok() {
                        outcome = Err(Error::Transport);
                    }
                }
                Ok(None) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    if !unconfirmed {
                        eprintln!("one-shot supervisor stop unconfirmed; retaining invocation");
                        unconfirmed = true;
                    }
                    outcome = Err(Error::Transport);
                }
            }
        }
        if outcome.is_err() && !exited && !requested_stop {
            continue;
        }
        if exited && drained() {
            return outcome;
        }
        let tick = if unconfirmed {
            Duration::from_secs(1)
        } else {
            Duration::from_millis(25)
        };
        if outcome.is_err() {
            std::thread::park_timeout(tick);
        } else if !matches!(
            cancelled.recv_timeout(tick),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            outcome = Err(Error::Cancelled);
        }
    }
}

#[cfg(test)]
#[test]
fn one_shot_unconfirmed_stop_retains_only_its_invocation() {
    // Inject a transient lack of exit evidence without losing a real child.
    // Even a later zero exit cannot make that review a valid approval.
    let home = tempfile::tempdir().unwrap();
    let scratch = Scratch::create(home.path()).unwrap();
    let path = scratch.0.clone();
    let (held, holding) = mpsc::channel();
    let (resume, barrier) = mpsc::channel();
    let limit = Duration::from_secs(10);
    let task = std::thread::spawn(move || {
        let _files = scratch;
        let (_stop, cancelled) = mpsc::channel();
        let mut first = true;
        settle(
            Ok(()),
            Instant::now() + limit,
            &cancelled,
            |stop| {
                if first {
                    first = false;
                    assert!(!stop);
                    return Err(io::Error::other("fixture: no stop receipt"));
                }
                assert!(stop);
                held.send(()).unwrap();
                barrier.recv_timeout(limit).unwrap();
                Ok(Some(0))
            },
            || true,
        )
    });
    holding.recv_timeout(limit).unwrap();
    assert!(path.is_dir() && !task.is_finished());
    let other = Scratch::create(home.path()).unwrap();
    assert_ne!(path, other.0);
    resume.send(()).unwrap();
    assert!(matches!(task.join().unwrap(), Err(Error::Transport)));
    assert!(!path.exists() && other.0.is_dir());
}
