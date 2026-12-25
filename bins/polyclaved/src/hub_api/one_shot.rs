//! Per-invocation files and launch policy for non-ACP, one-shot CLIs.
use super::*;
use polyclave_adapters::output::{env_launch_secrets, Redactor};
use polyclave_hub::{ReviewErrorClass, ReviewStage};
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
    pub store: Option<polyclave_store::Store>,
    pub repo_cwd: Option<String>,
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
        // Give the bounded unconfirmable-stop wait plus a named scheduling
        // grace time to finish and hand off to recovery.
        let wait = || {
            self.done.recv_timeout(
                polyclave_hub::UNCONFIRMABLE_STOP_WAIT_BOUND + polyclave_hub::CANCEL_DROP_GRACE,
            )
        };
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

    pub(super) fn execute(
        &self,
        spec: &polyclave_os::SpawnSpec,
        deadline: Instant,
        cancelled: &mpsc::Receiver<()>,
    ) -> HubResult<HubReply> {
        self.execute_with_stop_bound(
            spec,
            deadline,
            cancelled,
            polyclave_hub::UNCONFIRMABLE_STOP_WAIT_BOUND,
        )
    }

    fn execute_with_stop_bound(
        &self,
        spec: &polyclave_os::SpawnSpec,
        deadline: Instant,
        cancelled: &mpsc::Receiver<()>,
        stop_bound: Duration,
    ) -> HubResult<HubReply> {
        let secrets = env_launch_secrets(&spec.env).ok_or(Error::Credential)?;
        check_start(deadline, cancelled)?;
        let mut child = match polyclave_os::spawn_supervised(spec) {
            Ok(child) => child,
            Err(err) if polyclave_os::is_stop_unconfirmed(&err) => {
                let identity = polyclave_os::stop_unconfirmed_identity(&err).cloned();
                if let Some(store) = &self.store {
                    let boot = polyclave_os::boot_epoch().unwrap_or_default();
                    let _ = store.record_stop_unknown(
                        "one_shot",
                        None,
                        None,
                        self.repo_cwd.as_deref(),
                        &boot,
                        identity.as_ref().map(|id| (id.pid, id.started_at.as_str())),
                        "one-shot supervisor start stop unconfirmed",
                    );
                }
                polyclave_hub::hand_off_stop_unknown(polyclave_hub::StopUnknownRecord {
                    source: polyclave_hub::StopUnknownSource::OneShot,
                    turn_id: None,
                    identity,
                    reason: "one-shot supervisor start stop unconfirmed".into(),
                });
                return Err(Error::Transport);
            }
            Err(_) => return Err(Error::NotStarted),
        };
        let stdout = child.take_stdout().ok_or(Error::NotStarted)?;
        let mut stderr = child.take_stderr().ok_or(Error::NotStarted)?;
        // Spawn detached OS threads rather than `std::thread::scope` so an
        // unconfirmable descendant holding stdout/stderr open cannot hang the
        // caller past `stop_bound` when `execute` returns. Note: on the rare
        // StopUnknown path these reader/drain threads remain blocked on the
        // pipe read end until recovery excludes the descendant process tree
        // (or the descendant closes stdout/stderr), at which point EOF exits
        // them cleanly.
        let vendor = self.vendor;
        let events = self.events.clone();
        let reader_secrets = secrets.clone();
        let reader =
            std::thread::spawn(move || read_output(vendor, &events, stdout, &reader_secrets));
        let drain = std::thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
        let start = check_start(deadline, cancelled).and_then(|_| {
            child
                .go(self.prompt.as_bytes())
                .map_err(|_| Error::NotStarted)
        });
        let settled = settle_bounded(
            start,
            deadline,
            cancelled,
            stop_bound,
            |stop| {
                if stop {
                    child.cancel()?;
                }
                child.try_wait()
            },
            || reader.is_finished() && drain.is_finished(),
        );
        match settled {
            SettleOutcome::Confirmed(result) => {
                result?;
                drain
                    .join()
                    .map_err(|_| Error::Transport)?
                    .map_err(|_| Error::Transport)?;
                let output = reader.join().map_err(|_| Error::Transport)??;
                let reply = output.finish(&secrets, &self.events);
                let _ = self.events.send(ProviderEvent::Finished);
                Ok(reply)
            }
            SettleOutcome::StopUnknown(Unconfirmed { reason, cause }) => {
                let identity = child.abandon_unconfirmed();
                drop(reader);
                drop(drain);
                if let Some(store) = &self.store {
                    let boot = polyclave_os::boot_epoch().unwrap_or_default();
                    let _ = store.record_stop_unknown(
                        "one_shot",
                        None,
                        None,
                        self.repo_cwd.as_deref(),
                        &boot,
                        Some((identity.pid, identity.started_at.as_str())),
                        reason,
                    );
                }
                polyclave_hub::hand_off_stop_unknown(polyclave_hub::StopUnknownRecord {
                    source: polyclave_hub::StopUnknownSource::OneShot,
                    turn_id: None,
                    identity: Some(identity),
                    reason: reason.into(),
                });
                Err(match cause {
                    // Why the host asked for the stop, for example the deadline.
                    cause @ Error::ReviewFailed { .. } => cause,
                    _ => Error::Transport,
                })
            }
        }
    }
}

fn read_output(
    vendor: Vendor,
    events: &broadcast::Sender<ProviderEvent>,
    stdout: impl BufRead,
    secrets: &[String],
) -> HubResult<OneShotOutput> {
    let mut output = OneShotOutput::default();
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
                    output.push_text(&t, secrets, events);
                }
                AgentEvent::ReasoningDelta { text: r } => {
                    output.push_reasoning(&r, secrets, events);
                }
                AgentEvent::Finished { success: true } => {
                    saw_final_success = true;
                    if output.text.is_empty() && !output.text_redactor.has_pending() {
                        if let Some(fallback) = dsh_final_text.filter(|s| !s.trim().is_empty()) {
                            output.push_text(&fallback, secrets, events);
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
    if saw_error {
        // The CLI ended its own turn as failed. Its text may say why, but that
        // is not a signal the host can trust.
        return Err(failed(ReviewErrorClass::Unknown, ReviewStage::FinalOutput));
    }
    if vendor == Vendor::Dsh && !saw_final_success {
        return Err(failed(ReviewErrorClass::Protocol, ReviewStage::Unknown));
    }
    Ok(output)
}

#[derive(Default)]
struct OneShotOutput {
    text: String,
    reasoning: String,
    text_redactor: Redactor,
    reasoning_redactor: Redactor,
}

impl OneShotOutput {
    fn push_text(
        &mut self,
        chunk: &str,
        secrets: &[String],
        events: &broadcast::Sender<ProviderEvent>,
    ) {
        let safe = self.text_redactor.push(chunk, secrets);
        if !safe.is_empty() {
            self.text.push_str(&safe);
            let _ = events.send(ProviderEvent::Text(safe));
        }
    }

    fn push_reasoning(
        &mut self,
        chunk: &str,
        secrets: &[String],
        events: &broadcast::Sender<ProviderEvent>,
    ) {
        let safe = self.reasoning_redactor.push(chunk, secrets);
        if !safe.is_empty() {
            self.reasoning.push_str(&safe);
            let _ = events.send(ProviderEvent::Reasoning(safe));
        }
    }

    fn finish(mut self, secrets: &[String], events: &broadcast::Sender<ProviderEvent>) -> HubReply {
        let text_tail = self.text_redactor.finish(secrets);
        if !text_tail.is_empty() {
            self.text.push_str(&text_tail);
            let _ = events.send(ProviderEvent::Text(text_tail));
        }
        let reasoning_tail = self.reasoning_redactor.finish(secrets);
        if !reasoning_tail.is_empty() {
            self.reasoning.push_str(&reasoning_tail);
            let _ = events.send(ProviderEvent::Reasoning(reasoning_tail));
        }
        HubReply {
            text: self.text,
            reasoning: self.reasoning,
            ..Default::default()
        }
    }
}

fn check_start(deadline: Instant, cancelled: &mpsc::Receiver<()>) -> HubResult<()> {
    if !matches!(cancelled.try_recv(), Err(mpsc::TryRecvError::Empty)) {
        Err(Error::CancelledBeforeStart)
    } else if Instant::now() >= deadline {
        Err(failed(ReviewErrorClass::Timeout, ReviewStage::CliLaunch))
    } else {
        Ok(())
    }
}

enum SettleOutcome {
    Confirmed(HubResult<()>),
    StopUnknown(Unconfirmed),
}

struct Unconfirmed {
    reason: &'static str,
    /// What ended the invocation before its stop could not be confirmed.
    cause: Error,
}

fn stop_unknown(reason: &'static str, outcome: HubResult<()>) -> SettleOutcome {
    let cause = outcome.err().unwrap_or(Error::Transport);
    SettleOutcome::StopUnknown(Unconfirmed { reason, cause })
}

fn failed(class: ReviewErrorClass, stage: ReviewStage) -> Error {
    Error::ReviewFailed {
        class,
        stage,
        exit_code: None,
    }
}

/// Only a gate review reports classified failures. Every other caller keeps the
/// errors that it had before them.
pub(super) fn for_caller(policy: polyclave_adapters::acp::PermissionPolicy, error: Error) -> Error {
    match error {
        Error::ReviewFailed { .. }
            if policy != polyclave_adapters::acp::PermissionPolicy::Reviewer =>
        {
            Error::Transport
        }
        error => error,
    }
}

// Neither stdout EOF nor a successful cancel request is an exit receipt. Only
// this invocation waits on an uncertain stop, and only up to `stop_bound`,
// before returning `StopUnknown` for isolation recovery.
fn settle_bounded(
    mut outcome: HubResult<()>,
    deadline: Instant,
    cancelled: &mpsc::Receiver<()>,
    stop_bound: Duration,
    mut poll: impl FnMut(bool) -> io::Result<Option<i32>>,
    drained: impl Fn() -> bool,
) -> SettleOutcome {
    let mut exited = false;
    let mut requested_stop = false;
    let mut requested_stop_at: Option<Instant> = None;
    let mut wait_unconfirmed = false;
    let mut unconfirmed_since: Option<Instant> = None;
    let mut drain_deadline_start: Option<Instant> = None;
    let mut unconfirmed_reason = "one-shot supervisor stop unconfirmed";
    loop {
        if outcome.is_ok() && Instant::now() >= deadline {
            // The CLI was released with its prompt, so the model has the turn.
            outcome = Err(failed(ReviewErrorClass::Timeout, ReviewStage::ModelWait));
        }
        if !exited {
            let stop = outcome.is_err() && !requested_stop;
            if stop {
                requested_stop = true;
                requested_stop_at = Some(Instant::now());
            }
            match poll(stop) {
                Ok(Some(code)) => {
                    exited = true;
                    if code != 0 && outcome.is_ok() {
                        outcome = Err(Error::ReviewFailed {
                            class: ReviewErrorClass::ProcessExit,
                            stage: ReviewStage::Unknown,
                            exit_code: Some(code),
                        });
                    }
                }
                Ok(None) => {
                    if requested_stop_at.is_some_and(|at| at.elapsed() >= stop_bound) {
                        return stop_unknown(
                            "one-shot supervisor did not exit within stop bound",
                            outcome,
                        );
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    if !wait_unconfirmed {
                        eprintln!(
                            "one-shot supervisor stop unconfirmed; waiting up to {:?} before isolation recovery",
                            stop_bound
                        );
                        wait_unconfirmed = true;
                        unconfirmed_since = Some(Instant::now());
                        unconfirmed_reason = "one-shot supervisor wait stop unconfirmed";
                    }
                    if outcome.is_ok() {
                        outcome = Err(Error::Transport);
                    }
                }
            }
        }
        if outcome.is_err() && !exited && !requested_stop {
            continue;
        }
        if exited {
            if drained() {
                // An unconfirmed wait has already made the outcome an error.
                return SettleOutcome::Confirmed(outcome);
            }
            let since = *drain_deadline_start.get_or_insert_with(Instant::now);
            if since.elapsed() >= stop_bound {
                return stop_unknown(
                    "one-shot pipe drain unconfirmed after supervisor exit",
                    outcome,
                );
            }
        }
        if wait_unconfirmed && unconfirmed_since.is_some_and(|since| since.elapsed() >= stop_bound)
        {
            return stop_unknown(unconfirmed_reason, outcome);
        }
        let tick = Duration::from_millis(25);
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
fn settle(
    outcome: HubResult<()>,
    deadline: Instant,
    cancelled: &mpsc::Receiver<()>,
    poll: impl FnMut(bool) -> io::Result<Option<i32>>,
    drained: impl Fn() -> bool,
) -> HubResult<()> {
    match settle_bounded(
        outcome,
        deadline,
        cancelled,
        polyclave_hub::UNCONFIRMABLE_STOP_WAIT_BOUND,
        poll,
        drained,
    ) {
        SettleOutcome::Confirmed(res) => res,
        SettleOutcome::StopUnknown(_) => Err(Error::Transport),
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

#[cfg(test)]
#[test]
fn one_shot_settle_bounded_stops_waiting_on_unconfirmable_wait_or_pipe() {
    let (_stop, cancelled) = mpsc::channel();
    let bound = Duration::from_millis(120);
    let started = Instant::now();
    let res = settle_bounded(
        Ok(()),
        Instant::now() + Duration::from_secs(10),
        &cancelled,
        bound,
        |_stop| Err(io::Error::other("fixture: persistent stop unconfirmed")),
        || false,
    );
    assert!(
        matches!(res, SettleOutcome::StopUnknown(_)),
        "expected StopUnknown on persistent wait error"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "persistent wait error exceeded bound"
    );

    let started = Instant::now();
    let res = settle_bounded(
        Err(Error::Cancelled),
        Instant::now() + Duration::from_secs(10),
        &cancelled,
        bound,
        |_stop| Ok(Some(0)),
        || false,
    );
    assert!(
        matches!(res, SettleOutcome::StopUnknown(_)),
        "expected StopUnknown when pipe stays open past bound after exit"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "unconfirmable pipe drain exceeded bound"
    );
}
