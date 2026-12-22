//! Process and file primitives; stage code remains independent of platform APIs.
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

mod path;
#[cfg(unix)]
#[path = "unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
pub mod private_fs;
mod tree;
pub use tree::remove_tree;
#[cfg(target_os = "macos")]
pub use tree::volume_uuid;

#[cfg(unix)]
pub mod unix {
    pub use crate::platform::kill_scope;
}

/// Environment variable marking every process spawned for a turn so `kill_scope`
/// can terminate descendants that escaped the process group (e.g. via `setsid`).
pub const TURN_SCOPE_ENV: &str = "POLYCLAVE_TURN_SCOPE";

pub use path::{
    augmented_path_env, canonical_real_path, prepare_isolated_link, resolve_cli_binary,
};
pub use platform::{
    boot_epoch, create_private_dir, desktop_idle_secs, has_active_network_connection,
    is_owned_by_current_user, process_identity, process_start_key, scope_children, scope_subtree,
    stop_single_process, write_private_file,
};
#[cfg(target_os = "macos")]
pub use platform::{
    inspect_network_sockets, inspect_network_sockets_until, NetworkSocketStatus,
    DEFAULT_SOCKET_INSPECT_TIMEOUT,
};

/// Sample of a live process belonging to a turn scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessSample {
    pub pid: u32,
    pub ppid: u32,
    pub command_line: Vec<String>,
    pub cpu_time: Duration,
}

/// Returns the cumulative CPU time across `samples`.
///
/// Monotonically non-decreasing while the set of processes only grows; returns
/// `Duration::ZERO` for an empty slice.
pub fn tree_cpu_time(samples: &[ProcessSample]) -> Duration {
    samples.iter().fold(Duration::ZERO, |acc, sample| {
        acc.saturating_add(sample.cpu_time)
    })
}

/// Shared process-tree liveness probe for Hub and Worker turns.
///
/// A turn's own processes — the supervisor's child, whatever a launcher renamed
/// it to, and the MCP servers opened before the first answer — live for the whole
/// turn, so counting every scope member would report work forever. The probe
/// therefore records those processes as a baseline when `capture_baseline` is
/// called (by pid, never by name, because a real CLI may run under an Electron or
/// wrapper name) and reports only what appeared afterwards: a compile, a test, a
/// shell command, a dev server.
pub struct TurnScopeProbe {
    marker: Option<String>,
    root_pid: Option<u32>,
    baseline: Mutex<Option<std::collections::HashSet<u32>>>,
}

impl TurnScopeProbe {
    pub fn new(marker: Option<String>, root_pid: Option<u32>) -> Self {
        Self {
            marker,
            root_pid,
            baseline: Mutex::new(None),
        }
    }

    pub fn marker(&self) -> Option<&str> {
        self.marker.as_deref()
    }

    pub fn root_pid(&self) -> Option<u32> {
        self.root_pid
    }

    pub fn has_baseline(&self) -> bool {
        self.baseline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn is_in_baseline(&self, pid: u32) -> bool {
        self.baseline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|set| set.contains(&pid))
    }

    pub fn sample(&self) -> Vec<ProcessSample> {
        let (Some(marker), Some(root)) = (self.marker.as_deref(), self.root_pid) else {
            return Vec::new();
        };
        if marker.is_empty() {
            return Vec::new();
        }
        let baseline = self.baseline.lock().unwrap_or_else(|e| e.into_inner());
        scope_children(marker, Some(root))
            .into_iter()
            .filter(|sample| {
                !baseline
                    .as_ref()
                    .is_some_and(|set| set.contains(&sample.pid))
            })
            .collect()
    }

    pub fn children(&self) -> usize {
        self.sample().len()
    }

    pub fn cpu(&self) -> Duration {
        tree_cpu_time(&self.sample())
    }

    /// Captures the turn's baseline process set once.
    ///
    /// Two sources on purpose: the whole subtree by parent pid (a helper that was
    /// just forked may be mid-exec, so its marker cannot be read yet, and a
    /// marker-only baseline would miss it and later call it new work) plus every
    /// marker-carrying process that has escaped the tree.
    pub fn capture_baseline(&self) {
        let (Some(marker), Some(root)) = (self.marker.as_deref(), self.root_pid) else {
            return;
        };
        if marker.is_empty() {
            return;
        }
        let mut slot = self.baseline.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return;
        }
        let mut pids: std::collections::HashSet<u32> = scope_children(marker, Some(root))
            .into_iter()
            .map(|sample| sample.pid)
            .collect();
        pids.extend(scope_subtree(root).into_iter().map(|sample| sample.pid));
        *slot = Some(pids);
    }
}

/// Returns `true` if `command_line` identifies a turn's own long-lived MCP
/// server child, which must be excluded from `scope_children`.
///
/// Rule:
/// 1. `polyclaved` (or `polyclaved.exe`) invoked with subcommand `mcp-lead`,
///    `mcp`, or `mcp-server` as `argv[1]`.
/// 2. A dedicated MCP server executable whose basename is `mcp-lead`,
///    `mcp-server`, starts with `mcp-`, or ends with `-mcp` / `-mcp-server`.
/// 3. A script/package runner (`node`, `npx`, `python`, `python3`, `uv`,
///    `uvx`, `bun`, `deno`) whose non-inline-script argument names an MCP
///    server entrypoint (`mcp-lead`, `mcp-server`, `mcp-server-*`, `*-mcp`,
///    `*-mcp-server`, or `@modelcontextprotocol/server-*`).
pub(crate) fn is_turn_mcp_server(command_line: &[String]) -> bool {
    let Some(program) = command_line.first() else {
        return false;
    };
    let exe = normalized_exe_name(program);
    if exe == "polyclaved" {
        return command_line
            .get(1)
            .is_some_and(|arg| matches!(arg.as_str(), "mcp-lead" | "mcp" | "mcp-server"));
    }
    if is_mcp_server_name(&exe) {
        return true;
    }
    if matches!(
        exe.as_str(),
        "node" | "npx" | "python" | "python3" | "uv" | "uvx" | "bun" | "deno"
    ) {
        let mut skip_next = false;
        for arg in &command_line[1..] {
            if skip_next {
                skip_next = false;
                continue;
            }
            if matches!(arg.as_str(), "-c" | "-e" | "--eval") {
                skip_next = true;
                continue;
            }
            if arg.starts_with('-') || arg.contains(char::is_whitespace) {
                continue;
            }
            if arg.starts_with("@modelcontextprotocol/server-") {
                return true;
            }
            let name = normalized_exe_name(arg);
            if is_mcp_server_name(&name) {
                return true;
            }
        }
    }
    false
}

/// Normalized executable name: the last path component, lowercased, without `.exe`.
pub fn normalized_exe_name(arg: &str) -> String {
    let base = arg.rsplit(['/', '\\']).next().unwrap_or(arg);
    let lower = base.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

fn is_mcp_server_name(name: &str) -> bool {
    matches!(name, "mcp-lead" | "mcp-server")
        || (name.starts_with("mcp-") && name != "mcp-setup")
        || name.ends_with("-mcp")
        || name.ends_with("-mcp-server")
}

/// Child process handle whose entire process tree (process group on Unix, Job
/// Object on Windows) is terminated and drained on explicit cleanup or drop.
pub struct ManagedChild(platform::ManagedChild);

impl ManagedChild {
    /// Spawns `command` with piped stdin/stdout, inherited stderr, and its own
    /// isolated process tree.
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        platform::ManagedChild::spawn(command).map(Self)
    }

    /// Spawns `command` with piped stdin/stdout, inherited stderr and its own
    /// isolated process tree, carrying `POLYCLAVE_TURN_SCOPE=<marker>` in its
    /// environment. The marker is for the turn's own sweep; this child does not
    /// sweep it when it shuts down.
    pub fn spawn_scoped(command: &mut Command, marker: &str) -> io::Result<Self> {
        command.env(TURN_SCOPE_ENV, marker);
        platform::ManagedChild::spawn(command).map(Self)
    }

    /// Spawns `command` with piped stdin/stdout and inherited stderr while
    /// staying in the parent's Unix process group (used under [`Supervised`]).
    pub fn spawn_in_parent_group(command: &mut Command) -> io::Result<Self> {
        platform::ManagedChild::spawn_in_parent_group(command).map(Self)
    }

    /// Spawns `command` in the parent's Unix process group with
    /// `POLYCLAVE_TURN_SCOPE=<marker>` in its environment, for the turn's sweep only.
    pub fn spawn_in_parent_group_scoped(command: &mut Command, marker: &str) -> io::Result<Self> {
        command.env(TURN_SCOPE_ENV, marker);
        platform::ManagedChild::spawn_in_parent_group(command).map(Self)
    }

    /// Takes the child's stdin pipe handle.
    pub fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        self.0.take_stdin()
    }

    /// Takes the child's stdout pipe handle.
    pub fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        self.0.take_stdout()
    }

    /// Terminates the process tree without blocking to reap.
    pub fn kill_tree(&mut self) {
        self.0.kill_tree();
    }

    /// Terminates the process tree, reaps the direct child, and waits for the
    /// group/job to drain.
    pub fn kill_and_wait(&mut self) {
        self.0.kill_and_wait();
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.0.kill_and_wait();
    }
}

// A single absolute deadline covers all captured handles and the final Job
// accounting query. Keep the time budget testable without a Windows host.
#[cfg(any(windows, test))]
fn wait_job_until<T>(
    deadline: Instant,
    handles: impl IntoIterator<Item = T>,
    mut wait: impl FnMut(T, u32) -> io::Result<()>,
    mut query_active: impl FnMut() -> io::Result<u32>,
) -> io::Result<()> {
    for handle in handles {
        let remaining_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(u128::from(u32::MAX - 1)) as u32;
        wait(handle, remaining_ms)?;
    }
    // A racing descendant may not have appeared in either snapshot.
    loop {
        let active = query_active()?;
        if active == 0 {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Windows job still had {active} active processes after drain timeout"),
            ));
        }
        std::thread::park_timeout(remaining.min(Duration::from_millis(10)));
    }
}

/// Runs a trusted command in a managed process tree. Files in the caller's
/// private scratch directory avoid waiting on pipes held open by descendants.
pub fn cancellable_output(
    mut command: Command,
    scratch: &Path,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<std::process::Output> {
    use std::{fs::File, time::Duration};

    check()?;
    let stdout = scratch.join("command.stdout");
    let stderr = scratch.join("command.stderr");
    let mut child =
        platform::CommandTree::spawn(&mut command, File::create(&stdout)?, File::create(&stderr)?)?;
    let status = loop {
        if let Err(error) = check() {
            child.drain()?;
            return Err(error);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::park_timeout(Duration::from_millis(10));
    };
    Ok(std::process::Output {
        status,
        stdout: std::fs::read(stdout)?,
        stderr: std::fs::read(stderr)?,
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub started_at: String,
}

pub struct SpawnSpec {
    pub supervisor: PathBuf,
    pub worker: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    pub released: PathBuf,
}

#[derive(Debug)]
struct StopUnconfirmed {
    error: io::Error,
    identity: Option<ProcessIdentity>,
}

impl std::fmt::Display for StopUnconfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "supervisor stop unconfirmed: {}", self.error)
    }
}

impl std::error::Error for StopUnconfirmed {}

fn unconfirmed(error: io::Error) -> io::Error {
    io::Error::other(StopUnconfirmed {
        error,
        identity: None,
    })
}

fn unconfirmed_with_identity(error: io::Error, identity: Option<ProcessIdentity>) -> io::Error {
    io::Error::other(StopUnconfirmed { error, identity })
}

/// A failed start or wait with this error must not authorize workspace reuse.
/// Confirmation covers the owned group/Job, not an escaped Unix writer.
pub fn is_stop_unconfirmed(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<StopUnconfirmed>())
}

/// Returns the supervisor process identity attached to an unconfirmed-stop
/// error, when available.
pub fn stop_unconfirmed_identity(error: &io::Error) -> Option<&ProcessIdentity> {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<StopUnconfirmed>())
        .and_then(|inner| inner.identity.as_ref())
}

pub struct Supervised {
    process: platform::Process,
    control: Option<Box<dyn Write + Send>>,
    output: Option<BufReader<Box<dyn Read + Send>>>,
    stderr: Option<Box<dyn Read + Send>>,
    identity: ProcessIdentity,
    released: bool,
    stopped: bool,
}

impl Supervised {
    pub fn identity(&self) -> &ProcessIdentity {
        &self.identity
    }

    pub fn go(&mut self, prompt: &[u8]) -> io::Result<()> {
        if self.released || prompt.len() > MAX_PROMPT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid release",
            ));
        }
        let control = self
            .control
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "control closed"))?;
        self.released = true;
        write!(control, "go\n{}\n", prompt.len())?;
        control.write_all(prompt)?;
        control.flush()
    }

    pub fn take_stdout(&mut self) -> Option<BufReader<Box<dyn Read + Send>>> {
        self.output.take()
    }

    pub fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
        self.stderr.take()
    }

    /// Request termination. Only wait/try_wait or try_kill_and_wait confirms it.
    pub fn cancel(&mut self) -> io::Result<()> {
        self.control.take();
        let id = self.identity.clone();
        self.process
            .cancel()
            .map_err(|e| unconfirmed_with_identity(e, Some(id)))
    }

    pub fn try_wait(&mut self) -> io::Result<Option<i32>> {
        let id = self.identity.clone();
        let status = self
            .process
            .try_wait()
            .map_err(|e| unconfirmed_with_identity(e, Some(id)))?;
        if status.is_some() {
            self.stopped = true;
            self.process.cleanup_scope();
        }
        Ok(status)
    }

    pub fn wait(&mut self) -> io::Result<i32> {
        let id = self.identity.clone();
        let status = self
            .process
            .wait()
            .map_err(|e| unconfirmed_with_identity(e, Some(id)))?;
        self.stopped = true;
        self.process.cleanup_scope();
        Ok(status)
    }

    /// Force a bounded stop and require positive group/Job drain evidence.
    pub fn try_kill_and_wait(&mut self) -> io::Result<()> {
        self.control.take();
        if !self.stopped {
            let id = self.identity.clone();
            self.process
                .kill_and_wait()
                .map_err(|e| unconfirmed_with_identity(e, Some(id)))?;
            self.stopped = true;
        }
        Ok(())
    }

    /// Compatibility cleanup. Call try_kill_and_wait when reuse needs evidence.
    pub fn kill_and_wait(&mut self) {
        if let Err(error) = self.try_kill_and_wait() {
            let _ = writeln!(io::stderr(), "polyclave-os: {error}");
        }
    }

    /// Hand an unconfirmable supervisor handle to a background reaper thread so
    /// the caller returns within its bound without blocking in `Drop`.
    pub fn abandon_unconfirmed(mut self) -> ProcessIdentity {
        let identity = self.identity.clone();
        self.control.take();
        if !self.stopped {
            let _ = std::thread::Builder::new()
                .name("unconfirmed-stop-reaper".into())
                .spawn(move || {
                    self.kill_and_wait();
                });
        }
        identity
    }
}

impl Drop for Supervised {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

pub fn spawn_supervised(spec: &SpawnSpec) -> io::Result<Supervised> {
    let handle = platform::spawn(spec)?;
    let mut process = handle.process;
    let mut control = Some(handle.control);
    let result = (|| {
        let mut output = BufReader::new(handle.stdout);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("supervisor-ready".into())
            .spawn(move || {
                let mut ready = String::new();
                let res = (&mut output).take(2048).read_line(&mut ready);
                let _ = tx.send((output, ready, res));
            })?;
        let (output, ready, read_res) = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "supervisor ready timed out"))?;
        read_res?;
        let ready = ready.trim_end_matches(['\r', '\n']);
        let ready = ready.strip_prefix("ready\t").ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "invalid supervisor ready")
        })?;
        let identity = process_identity(process.pid())?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "supervisor exited before ready")
        })?;
        if identity.started_at != ready {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "identity changed",
            ));
        }
        Ok((output, identity))
    })();
    let (output, identity) = match result {
        Ok(v) => v,
        Err(error) => {
            control.take();
            // A broken wrapper may never observe EOF or even install its
            // parent guard. Reap it here, before the caller can retry.
            let identity = process_identity(process.pid()).ok().flatten();
            process
                .kill_and_wait()
                .map_err(|e| unconfirmed_with_identity(e, identity))?;
            return Err(error);
        }
    };
    Ok(Supervised {
        process,
        control,
        output: Some(output),
        stderr: Some(handle.stderr),
        identity,
        released: false,
        stopped: false,
    })
}

pub fn kill_process_tree(identity: &ProcessIdentity) -> io::Result<()> {
    platform::kill_process_tree(identity)
}

pub(crate) struct Pipes {
    process: platform::Process,
    control: Box<dyn Write + Send>,
    stdout: Box<dyn Read + Send>,
    stderr: Box<dyn Read + Send>,
}

const MAX_PROMPT: usize = 16 * 1024 * 1024;

pub(crate) fn wrapper_arguments(spec: &SpawnSpec) -> Vec<OsString> {
    let mut args = vec![
        "--supervisor-exec".into(),
        spec.released.as_os_str().to_owned(),
        spec.worker.as_os_str().to_owned(),
    ];
    args.extend(spec.args.iter().cloned());
    args
}

/// Runs synchronously, before initialization of the host runtime.
pub fn supervisor_exec_entry(args: &[OsString]) -> io::Result<i32> {
    let [marker, worker, worker_args @ ..] = args else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid supervisor invocation",
        ));
    };
    let identity = process_identity(std::process::id())?
        .ok_or_else(|| io::Error::other("supervisor identity unavailable"))?;
    println!("ready\t{}", identity.started_at);
    io::stdout().flush()?;
    let mut control = BufReader::new(io::stdin());
    let mut go = [0; 3];
    if control.read_exact(&mut go).is_err() || &go != b"go\n" {
        return Ok(125);
    }
    let mut len = String::new();
    (&mut control).take(32).read_line(&mut len)?;
    let len = len
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&n| n <= MAX_PROMPT)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid input length"))?;
    let mut prompt = vec![0; len];
    control.read_exact(&mut prompt)?;
    write_private_file(Path::new(marker), b"released\n")?;
    platform::sync_marker_parent(Path::new(marker))?;
    platform::guard_parent(control)?;
    let mut child = Command::new(worker)
        .args(worker_args)
        .stdin(Stdio::piped())
        .spawn()?;
    let input = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("no worker stdin"))?;
    let pump = std::thread::spawn(move || {
        let mut input = input;
        let _ = input.write_all(&prompt);
    });
    let status = child.wait()?;
    platform::finish_parent_guard()?;
    let _ = pump.join();
    Ok(status.code().unwrap_or(1))
}

pub fn is_supervisor_argument(argument: &OsStr) -> bool {
    argument == "--supervisor-exec"
}

/// Unix process groups may not contain descendants which started a new session.
pub fn hard_stop_excludes_writers() -> bool {
    cfg!(windows)
}

pub fn exclude_old_supervisor(identity: &ProcessIdentity) -> io::Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match kill_process_tree(identity) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        if process_identity(identity.pid)?.as_ref() != Some(identity) {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "old supervisor did not exit",
            ));
        }
        std::thread::park_timeout(std::time::Duration::from_millis(20));
    }
}

const CREDENTIAL_CACHE_TTL: Duration = Duration::from_secs(60);
type CredentialKey = (String, String);
type CredentialSlot = Arc<Mutex<Option<(String, Instant)>>>;
type CredentialCache = HashMap<CredentialKey, CredentialSlot>;
static CREDENTIAL_CACHE: OnceLock<Mutex<CredentialCache>> = OnceLock::new();

fn credential_slot(cache: &Mutex<CredentialCache>, key: &CredentialKey) -> CredentialSlot {
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key.clone())
        .or_default()
        .clone()
}

fn update_cached_credential(slot: &mut Option<(String, Instant)>, value: &str, now: Instant) {
    if value.is_empty() {
        *slot = None;
    } else {
        *slot = Some((value.to_owned(), now));
    }
}

fn cached_read(
    slot: &mut Option<(String, Instant)>,
    ttl: Duration,
    clock: impl Fn() -> Instant,
    load: impl FnOnce() -> io::Result<String>,
) -> io::Result<String> {
    if let Some((value, inserted)) = slot.as_ref() {
        if clock().saturating_duration_since(*inserted) < ttl {
            return Ok(value.clone());
        }
    }
    *slot = None;
    let value = load()?;
    update_cached_credential(slot, &value, clock());
    Ok(value)
}

/// Reads an explicitly bound native credential without caching.
/// Never falls back to a mock store.
pub fn read_provider_credential(service: &str, account: &str) -> io::Result<String> {
    #[cfg(target_os = "macos")]
    {
        read_macos_keychain(service, account)
    }
    #[cfg(windows)]
    {
        keyring::Entry::new(service, account)
            .and_then(|entry| entry.get_password())
            .map_err(|_| io::Error::other("native credential unavailable"))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (service, account);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "native credential store is not configured",
        ))
    }
}

/// macOS reads go through Apple's `/usr/bin/security` instead of the Keychain
/// API in this process. A locally signed build has no Team ID, so the Keychain
/// records each "Always Allow" against the binary's cdhash, which changes on
/// every rebuild and brings the prompt back. `security` is Apple-signed at a
/// fixed path, so one grant to it lasts across rebuilds. The secret travels
/// only over the child's stdout pipe; stderr is discarded.
#[cfg(target_os = "macos")]
fn read_macos_keychain(service: &str, account: &str) -> io::Result<String> {
    let output = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", service, "-a", account, "-w"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| io::Error::other("native credential unavailable"))?;
    parse_security_password(output.status.success(), output.stdout)
}

/// `security find-generic-password -w` prints the password followed by one
/// newline. Anything else (failure, non-UTF-8 output) is "unavailable".
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_security_password(success: bool, mut stdout: Vec<u8>) -> io::Result<String> {
    if !success {
        return Err(io::Error::other("native credential unavailable"));
    }
    if stdout.last() == Some(&b'\n') {
        stdout.pop();
    }
    String::from_utf8(stdout).map_err(|_| io::Error::other("native credential unavailable"))
}

/// Reads a native credential, caching successful non-empty reads for 60 seconds.
/// A key deleted in the desktop app (a separate process) may still be used by
/// the daemon for up to 60 seconds.
pub fn read_provider_credential_cached(service: &str, account: &str) -> io::Result<String> {
    let key = (service.to_owned(), account.to_owned());
    let slot = credential_slot(
        CREDENTIAL_CACHE.get_or_init(|| Mutex::new(CredentialCache::new())),
        &key,
    );
    let mut cached = slot.lock().unwrap_or_else(|e| e.into_inner());
    cached_read(&mut cached, CREDENTIAL_CACHE_TTL, Instant::now, || {
        read_provider_credential(service, account)
    })
}

#[cfg(any(target_os = "macos", windows))]
pub fn write_provider_credential(service: &str, account: &str, value: &str) -> io::Result<()> {
    let key = (service.to_owned(), account.to_owned());
    let slot = credential_slot(
        CREDENTIAL_CACHE.get_or_init(|| Mutex::new(CredentialCache::new())),
        &key,
    );
    let mut cached = slot.lock().unwrap_or_else(|e| e.into_inner());
    keyring::Entry::new(service, account)
        .and_then(|entry| entry.set_password(value))
        .map_err(|_| io::Error::other("native credential could not be saved"))?;
    update_cached_credential(&mut cached, value, Instant::now());
    Ok(())
}

#[cfg(test)]
mod credential_cache_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn cache_timestamp_is_taken_after_loading() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let mut slot = None;
        cached_read(
            &mut slot,
            CREDENTIAL_CACHE_TTL,
            || clock.get(),
            || {
                clock.set(start + CREDENTIAL_CACHE_TTL);
                Ok("token".into())
            },
        )
        .unwrap();
        assert_eq!(slot.unwrap().1, start + CREDENTIAL_CACHE_TTL);
    }

    #[test]
    fn security_output_drops_only_the_trailing_newline() {
        assert_eq!(
            parse_security_password(true, b"tok en\n".to_vec()).unwrap(),
            "tok en"
        );
        assert_eq!(
            parse_security_password(true, b"token".to_vec()).unwrap(),
            "token"
        );
        assert_eq!(
            parse_security_password(true, b"a\n\n".to_vec()).unwrap(),
            "a\n"
        );
        assert_eq!(parse_security_password(true, Vec::new()).unwrap(), "");
    }

    #[test]
    fn failed_or_non_utf8_security_output_is_unavailable() {
        let err = parse_security_password(false, b"token\n".to_vec()).unwrap_err();
        assert_eq!(err.to_string(), "native credential unavailable");
        assert!(parse_security_password(true, vec![0xff, b'\n']).is_err());
    }

    #[test]
    fn slots_are_shared_per_key_and_independent_between_keys() {
        let cache = Mutex::new(CredentialCache::new());
        let first = ("service".into(), "first".into());
        let second = ("service".into(), "second".into());
        let slot = credential_slot(&cache, &first);
        let guard = slot.lock().unwrap();
        assert!(Arc::ptr_eq(&slot, &credential_slot(&cache, &first)));
        assert!(credential_slot(&cache, &second).try_lock().is_ok());
        drop(guard);
    }

    #[test]
    fn reads_are_cached_until_expiry_and_scoped_by_key() {
        let mut cache = None;
        let now = Instant::now();
        let calls = Cell::new(0);
        let load = || {
            calls.set(calls.get() + 1);
            Ok("token".to_owned())
        };
        assert_eq!(
            cached_read(&mut cache, CREDENTIAL_CACHE_TTL, || now, load).unwrap(),
            "token"
        );
        assert_eq!(
            cached_read(
                &mut cache,
                CREDENTIAL_CACHE_TTL,
                || now + CREDENTIAL_CACHE_TTL - Duration::from_secs(1),
                load
            )
            .unwrap(),
            "token"
        );
        assert_eq!(calls.get(), 1);
        let mut other = None;
        cached_read(&mut other, CREDENTIAL_CACHE_TTL, || now, load).unwrap();
        cached_read(
            &mut cache,
            CREDENTIAL_CACHE_TTL,
            || now + CREDENTIAL_CACHE_TTL,
            load,
        )
        .unwrap();
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn errors_and_empty_values_are_not_cached() {
        let mut cache = None;
        let now = Instant::now();
        assert!(cached_read(
            &mut cache,
            CREDENTIAL_CACHE_TTL,
            || now,
            || Err(io::Error::other("failure"))
        )
        .is_err());
        assert_eq!(
            cached_read(
                &mut cache,
                CREDENTIAL_CACHE_TTL,
                || now,
                || Ok(String::new())
            )
            .unwrap(),
            ""
        );
        assert_eq!(
            cached_read(
                &mut cache,
                CREDENTIAL_CACHE_TTL,
                || now,
                || Ok("fresh".into())
            )
            .unwrap(),
            "fresh"
        );
    }

    #[test]
    fn successful_write_replaces_or_removes_cached_value() {
        let mut cache = None;
        let now = Instant::now();
        update_cached_credential(&mut cache, "old", now);
        update_cached_credential(&mut cache, "new", now);
        assert_eq!(
            cached_read(
                &mut cache,
                CREDENTIAL_CACHE_TTL,
                || now,
                || panic!("unexpected load")
            )
            .unwrap(),
            "new"
        );
        update_cached_credential(&mut cache, "", now);
        assert_eq!(
            cached_read(
                &mut cache,
                CREDENTIAL_CACHE_TTL,
                || now,
                || Ok("loaded".into())
            )
            .unwrap(),
            "loaded"
        );
    }
}

#[cfg(test)]
mod scope_probe_tests {
    use super::*;

    #[test]
    fn tree_cpu_time_sums_samples_and_returns_zero_for_empty() {
        assert_eq!(tree_cpu_time(&[]), Duration::ZERO);
        let samples = vec![
            ProcessSample {
                pid: 10,
                ppid: 1,
                command_line: vec!["cargo".into(), "test".into()],
                cpu_time: Duration::from_millis(120),
            },
            ProcessSample {
                pid: 11,
                ppid: 10,
                command_line: vec!["rustc".into()],
                cpu_time: Duration::from_millis(380),
            },
        ];
        assert_eq!(tree_cpu_time(&samples), Duration::from_millis(500));
    }

    #[test]
    fn is_turn_mcp_server_matches_mcp_lead_and_servers_not_ordinary_commands() {
        assert!(is_turn_mcp_server(&[
            "/usr/local/bin/polyclaved".into(),
            "mcp-lead".into(),
            "--port".into(),
            "4310".into(),
        ]));
        assert!(is_turn_mcp_server(&[
            r"C:\Program Files\Polyclave\polyclaved.exe".into(),
            "mcp-lead".into(),
        ]));
        assert!(is_turn_mcp_server(&[
            "/usr/local/bin/playwright-mcp".into(),
        ]));
        assert!(is_turn_mcp_server(&[
            "npx".into(),
            "-y".into(),
            "@modelcontextprotocol/server-filesystem".into(),
            "/tmp".into(),
        ]));

        assert!(!is_turn_mcp_server(&[]));
        assert!(!is_turn_mcp_server(&[
            "/usr/local/bin/polyclaved".into(),
            "mcp-setup".into(),
        ]));
        assert!(!is_turn_mcp_server(&[
            "grep".into(),
            "mcp-lead".into(),
            "src/".into(),
        ]));
        assert!(!is_turn_mcp_server(&[
            "/bin/sh".into(),
            "-c".into(),
            "cargo test mcp-lead".into(),
        ]));
        assert!(!is_turn_mcp_server(&[
            "python3".into(),
            "-c".into(),
            "print('mcp-server')".into(),
        ]));
    }
}

#[cfg(test)]
mod job_deadline_tests {
    use super::*;

    #[test]
    fn expired_job_budget_means_only_zero_time_probes_even_after_signalled_handles() {
        let mut seen = Vec::new();
        let mut queries = 0;
        let err = wait_job_until(
            Instant::now(),
            [1, 2, 3],
            |handle, timeout| {
                seen.push((handle, timeout));
                Ok(())
            },
            || {
                queries += 1;
                Ok(1)
            },
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(seen, [(1, 0), (2, 0), (3, 0)]);
        assert_eq!(queries, 1);
    }

    #[test]
    fn job_drain_needs_handle_and_final_accounting_evidence() {
        let deadline = Instant::now() + Duration::from_secs(2);
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let err = wait_job_until(deadline, [()], |_, _| Err(denied()), || Ok(0)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        let err = wait_job_until(deadline, [()], |_, _| Ok(()), || Err(denied())).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        wait_job_until(deadline, [()], |_, _| Ok(()), || Ok(0)).unwrap();
    }
}
