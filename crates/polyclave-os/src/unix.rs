use super::{
    is_turn_mcp_server, wrapper_arguments, Pipes, ProcessIdentity, ProcessSample, SpawnSpec,
    TURN_SCOPE_ENV,
};
use std::collections::{HashMap, HashSet};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) struct ManagedChild {
    child: Option<Child>,
    isolated_group: bool,
}

impl ManagedChild {
    pub(crate) fn spawn(command: &mut Command) -> io::Result<Self> {
        Self::spawn_inner(command, true)
    }

    pub(crate) fn spawn_in_parent_group(command: &mut Command) -> io::Result<Self> {
        Self::spawn_inner(command, false)
    }

    fn spawn_inner(command: &mut Command, isolated_group: bool) -> io::Result<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if isolated_group {
            command.process_group(0);
        }
        command.spawn().map(|child| Self {
            child: Some(child),
            isolated_group,
        })
    }

    pub(crate) fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        self.child
            .as_mut()
            .and_then(|c| c.stdin.take())
            .map(|s| Box::new(s) as Box<dyn Write + Send>)
    }

    pub(crate) fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        self.child
            .as_mut()
            .and_then(|c| c.stdout.take())
            .map(|s| Box::new(s) as Box<dyn Read + Send>)
    }

    pub(crate) fn kill_tree(&mut self) {
        if let Some(child) = self.child.as_mut() {
            kill_tree_with(
                child,
                self.isolated_group,
                signal_group,
                Child::kill,
                report_stderr,
            );
        }
    }

    /// Kills this child's tree and its process group. It deliberately does not
    /// sweep `POLYCLAVE_TURN_SCOPE`: a bridge or a Worker is a child of the turn,
    /// not its owner, and a sweep from here would kill its own supervisor (and, in
    /// tests, every sibling that shares the inherited marker). The turn's owner —
    /// `Process`, the supervisor handle the runner holds — does the sweep.
    pub(crate) fn kill_and_wait(&mut self) {
        if let Some(mut child) = self.child.take() {
            kill_and_wait_child(&mut child, self.isolated_group);
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

const KILL_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

fn is_eperm(err: &io::Error) -> bool {
    err.raw_os_error() == Some(libc::EPERM)
}

fn report_stderr(msg: &str) {
    // A best-effort write: `eprintln!` panics when stderr is broken, and
    // this runs from `Drop`, so a panic here could abort while unwinding.
    let _ = writeln!(std::io::stderr(), "{msg}");
}

fn kill_tree_with<FG, FK, FR>(
    child: &mut Child,
    isolated_group: bool,
    mut signal_group_fn: FG,
    mut kill_child_fn: FK,
    mut report: FR,
) where
    FG: FnMut(i32, i32) -> io::Result<()>,
    FK: FnMut(&mut Child) -> io::Result<()>,
    FR: FnMut(&str),
{
    if let Ok(pid) = i32::try_from(child.id()) {
        signal_descendants_deepest_first(pid);
        if isolated_group {
            if let Err(err) = signal_group_fn(pid, libc::SIGKILL) {
                if is_eperm(&err) {
                    report(&format!(
                        "polyclave-os: kill_tree signal_group refused pid={pid}: {err}"
                    ));
                    return;
                }
            }
        }
    }
    if let Err(err) = kill_child_fn(child) {
        if is_eperm(&err) {
            report(&format!(
                "polyclave-os: kill_tree kill refused pid={}: {err}",
                child.id()
            ));
        }
    }
}

// Only query a direct child owned by this handle. WNOWAIT keeps the leader's
// PID pinned even after exit; ECHILD is *not* permission to signal a numeric PGID.
fn exited_unreaped(pid: i32) -> io::Result<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // libc exposes the accessor on both Darwin and Linux (not a field on Linux).
    Ok(unsafe { info.si_pid() } == pid)
}

fn wait_for_exit_without_reaping(pid: i32, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        match exited_unreaped(pid) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "timed out waiting for pid {pid} to exit after {}ms",
                    timeout.as_millis()
                ),
            ));
        }
        std::thread::park_timeout(remaining.min(Duration::from_millis(10)));
    }
}

fn wait_for_group_gone(pgid: i32, deadline: Instant) -> io::Result<()> {
    loop {
        // Read only after reaping. Reuse can cause a conservative failure but
        // never a signal to another group. EPERM is not evidence of absence.
        // Darwin answers EPERM while only zombies remain in the group; they
        // are reaped shortly, so keep asking until ESRCH or the deadline.
        let mut last = None;
        if unsafe { libc::kill(-pgid, 0) } != 0 {
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::ESRCH) => return Ok(()),
                Some(libc::EINTR) => {}
                Some(libc::EPERM) => last = Some(err),
                _ => return Err(err),
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(last.unwrap_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "process group still present")
            }));
        }
        std::thread::park_timeout(remaining.min(Duration::from_millis(10)));
    }
}

fn drain_owned_group(mut child: Child) -> io::Result<std::process::ExitStatus> {
    let pgid = child.id() as i32;
    let deadline = Instant::now() + KILL_WAIT_TIMEOUT;
    let result = (|| {
        if !exited_unreaped(pgid)? {
            if signal_group(pgid, libc::SIGKILL).is_err() {
                // Still try to stop and reap our own child, even on refusal.
                let _ = child.kill();
            }
            wait_for_exit_without_reaping(
                pgid,
                deadline.saturating_duration_since(Instant::now()),
            )?;
        }
        // Covers ordinary exit and helpers forked during cancellation. Darwin
        // may refuse a zombie-only group; require kernel-confirmed absence below.
        let _ = signal_group(pgid, libc::SIGKILL);
        // waitid(WNOWAIT) can report the exit a moment before waitpid can
        // collect it; poll within the same deadline.
        loop {
            if let Some(status) = child.try_wait()? {
                break Ok(status);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break Err(io::Error::other("missing child exit status"));
            }
            std::thread::park_timeout(remaining.min(Duration::from_millis(10)));
        }
    })();
    let status = match result {
        Ok(status) => status,
        Err(error) => {
            // No more signalling. Retain a reaper for a delayed child exit
            // without blocking the caller or declaring the workspace safe.
            let _ = std::thread::Builder::new().spawn(move || {
                let _ = child.wait();
            });
            return Err(error);
        }
    };
    wait_for_group_gone(pgid, deadline)?;
    Ok(status)
}

pub(crate) struct CommandTree(Option<Child>);

impl CommandTree {
    pub(crate) fn spawn(command: &mut Command, stdout: File, stderr: File) -> io::Result<Self> {
        command
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .process_group(0)
            .spawn()
            .map(|child| Self(Some(child)))
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        let pid = self.0.as_ref().expect("running command").id() as i32;
        match exited_unreaped(pid) {
            Ok(false) => Ok(None),
            Ok(true) => self.drain().map(Some),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(None),
            Err(error) => {
                self.drain()?;
                Err(error)
            }
        }
    }

    pub(crate) fn drain(&mut self) -> io::Result<std::process::ExitStatus> {
        drain_owned_group(self.0.take().expect("running command")).map_err(|err| {
            super::unconfirmed(io::Error::other(format!("command stop unconfirmed: {err}")))
        })
    }
}

impl Drop for CommandTree {
    fn drop(&mut self) {
        if self.0.is_some() {
            if let Err(err) = self.drain() {
                report_stderr(&err.to_string());
            }
        }
    }
}

pub(crate) struct Process {
    child: Option<Child>,
    scope: Option<String>,
    cancel_deadline: Option<Instant>,
}

impl Process {
    pub(crate) fn pid(&self) -> u32 {
        self.child.as_ref().expect("running supervisor").id()
    }

    pub(crate) fn cancel(&mut self) -> io::Result<()> {
        // Give the wrapper its normal EOF guard grace period. A stuck or
        // missing guard cannot keep resetting the host's deadline.
        self.cancel_deadline
            .get_or_insert_with(|| Instant::now() + GUARD_GRACE);
        Ok(())
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<i32>> {
        let child = self
            .child
            .as_ref()
            .ok_or_else(|| io::Error::other("missing supervisor"))?;
        let expired = self
            .cancel_deadline
            .is_some_and(|deadline| Instant::now() >= deadline);
        if !expired && !exited_unreaped(child.id() as i32)? {
            return Ok(None);
        }
        self.drain().map(Some)
    }

    pub(crate) fn wait(&mut self) -> io::Result<i32> {
        loop {
            if let Some(code) = self.try_wait()? {
                return Ok(code);
            }
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }

    pub(crate) fn cleanup_scope(&mut self) {
        if let Some(marker) = self.scope.take() {
            let _ = kill_scope(&marker);
        }
    }

    fn drain(&mut self) -> io::Result<i32> {
        let child = self
            .child
            .take()
            .ok_or_else(|| io::Error::other("missing supervisor"))?;
        drain_owned_group(child).map(exit_code)
    }

    pub(crate) fn kill_and_wait(&mut self) -> io::Result<()> {
        let result = self.drain();
        self.cleanup_scope();
        result.map(|_| ())
    }
}

fn kill_and_wait_child(child: &mut Child, isolated_group: bool) {
    kill_and_wait_child_with(
        child,
        isolated_group,
        KILL_WAIT_TIMEOUT,
        signal_group,
        Child::kill,
        report_stderr,
    );
}

/// Reaps a child without ever blocking past `timeout`: `child.wait()` on a process
/// that cannot be killed would hang the caller, and a child left unreaped stays a
/// zombie that `kill(pid, 0)` reports as alive.
fn reap_bounded(child: &mut Child, timeout: Duration, report: &mut impl FnMut(&str)) {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => {
                if Instant::now() >= deadline {
                    report(&format!(
                        "polyclave-os: child {} still running after SIGKILL; leaving it to the OS",
                        child.id()
                    ));
                    return;
                }
                std::thread::park_timeout(Duration::from_millis(10));
            }
        }
    }
}

fn kill_and_wait_child_with<FG, FK, FR>(
    child: &mut Child,
    isolated_group: bool,
    wait_timeout: Duration,
    mut signal_group_fn: FG,
    mut kill_child_fn: FK,
    mut report: FR,
) where
    FG: FnMut(i32, i32) -> io::Result<()>,
    FK: FnMut(&mut Child) -> io::Result<()>,
    FR: FnMut(&str),
{
    if let Ok(pid) = i32::try_from(child.id()) {
        for _ in 0..2 {
            signal_descendants_deepest_first(pid);
        }
        if isolated_group {
            if let Err(err) = signal_group_fn(pid, libc::SIGKILL) {
                if is_eperm(&err) {
                    // The group cannot be signalled, but the child itself may still be
                    // killable: fall back to it and reap, rather than leaving a live
                    // child behind.
                    report(&format!(
                        "polyclave-os: kill_and_wait_child signal_group refused pid={pid}: {err}"
                    ));
                    match kill_child_fn(child) {
                        Err(kill_err) if is_eperm(&kill_err) => {
                            report(&format!(
                                "polyclave-os: kill_and_wait_child kill also refused pid={pid}: {kill_err}"
                            ));
                            // Nothing could be signalled: reap whatever has already
                            // exited so a later exit cannot become a zombie, and never
                            // wait past the bound.
                            reap_bounded(child, wait_timeout, &mut report);
                            return;
                        }
                        _ => {
                            reap_bounded(child, wait_timeout, &mut report);
                            return;
                        }
                    }
                }
            }
            if let Err(err) = kill_child_fn(child) {
                if is_eperm(&err) {
                    report(&format!(
                        "polyclave-os: kill_and_wait_child kill refused pid={pid}: {err}"
                    ));
                    return;
                }
            }
            // Keep `child` unreaped while signaling the group a second time so
            // the kernel cannot recycle `pgid` before any concurrent fork dies.
            if let Err(err) = wait_for_exit_without_reaping(pid, wait_timeout) {
                // The child did not exit within the bound. Reap whatever we can and
                // report: a refused signal must never turn into an unbounded wait.
                report(&format!(
                    "polyclave-os: wait_for_exit_without_reaping pid={pid}: {err}"
                ));
                let _ = kill_child_fn(child);
                reap_bounded(child, wait_timeout, &mut report);
                return;
            }
            // Opportunistic second signal: the kernel cannot recycle `pgid` before a
            // concurrent fork dies. A refusal here is reported, never fatal — macOS
            // answers EPERM once the leader has exited, and the child still needs
            // reaping.
            if let Err(err) = signal_group_fn(pid, libc::SIGKILL) {
                if is_eperm(&err) {
                    report(&format!(
                        "polyclave-os: kill_and_wait_child second signal_group refused pid={pid}: {err}"
                    ));
                }
            }
            reap_bounded(child, wait_timeout, &mut report);
            let _ = wait_for_group_gone(pid, Instant::now() + Duration::from_secs(2));
            return;
        }
    }
    if let Err(err) = kill_child_fn(child) {
        if is_eperm(&err) {
            report(&format!(
                "polyclave-os: kill_and_wait_child kill refused pid={}: {err}",
                child.id()
            ));
            return;
        }
    }
    let _ = child.wait();
}

fn exit_code(status: std::process::ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(1))
}

pub(crate) fn spawn(spec: &SpawnSpec) -> io::Result<Pipes> {
    let scope = spec
        .env
        .iter()
        .rev()
        .find(|(k, _)| k == TURN_SCOPE_ENV)
        .and_then(|(_, v)| v.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut child = Command::new(&spec.supervisor)
        .args(wrapper_arguments(spec))
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(spec.env.iter().cloned())
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let control = Box::new(child.stdin.take().expect("piped stdin"));
    let stdout = Box::new(child.stdout.take().expect("piped stdout"));
    let stderr = Box::new(child.stderr.take().expect("piped stderr"));
    Ok(Pipes {
        process: Process {
            child: Some(child),
            scope,
            cancel_deadline: None,
        },
        control,
        stdout,
        stderr,
    })
}

pub fn create_private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

pub fn is_owned_by_current_user(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.uid() == unsafe { libc::geteuid() }
}

pub fn write_private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

pub(crate) fn sync_marker_parent(path: &Path) -> io::Result<()> {
    File::open(
        path.parent()
            .ok_or_else(|| io::Error::other("missing marker directory"))?,
    )?
    .sync_all()
}

pub(crate) fn prepare_isolated_link(source: &Path, destination: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(source, destination)
}

fn signal_group(pgid: i32, sig: i32) -> io::Result<()> {
    if unsafe { libc::kill(-pgid, sig) } == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(err)
    }
}

const GUARD_GRACE: Duration = Duration::from_secs(2);

fn guard_group() -> io::Result<i32> {
    let group = unsafe { libc::getpgrp() };
    if group <= 1 || group != std::process::id() as i32 {
        return Err(io::Error::other("supervisor is not its group leader"));
    }
    Ok(group)
}

pub(crate) fn guard_parent(mut pipe: impl Read + Send + 'static) -> io::Result<()> {
    let group = guard_group()?;
    extern "C" fn swallow_term(_: i32) {}
    if unsafe {
        libc::signal(
            libc::SIGTERM,
            swallow_term as *const () as libc::sighandler_t,
        )
    } == libc::SIG_ERR
    {
        return Err(io::Error::last_os_error());
    }
    std::thread::Builder::new()
        .name("control-pipe-eof".into())
        .spawn(move || {
            // Only the host has the pipe's write end. EOF remains authoritative after go.
            let _ = io::copy(&mut pipe, &mut io::sink());
            let _ = signal_group(group, libc::SIGTERM);
            std::thread::park_timeout(GUARD_GRACE);
            if let Err(err) = signal_group(group, libc::SIGKILL) {
                report_stderr(&format!("polyclave-os: guard stop unconfirmed: {err}"));
                std::process::exit(125);
            }
        })
        .map(|_| ())
}

pub(crate) fn finish_parent_guard() -> io::Result<()> {
    let mut fd = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLHUP,
        revents: 0,
    };
    // If the root Worker exits first on TERM, the wrapper must remain alive to
    // enforce the guard's KILL deadline for any remaining descendants.
    let rc = unsafe { libc::poll(&mut fd, 1, 0) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    let group = guard_group()?;
    let disconnected = fd.revents & (libc::POLLHUP | libc::POLLERR) != 0;
    // A snapshot is a hint about whether to offer TERM grace, never proof
    // that the group is gone. The host always confirms via drain_owned_group.
    if !disconnected && group_members(group).is_ok_and(|members| members.is_empty()) {
        return Ok(());
    }
    signal_group(group, libc::SIGTERM)?;
    let deadline = Instant::now() + GUARD_GRACE;
    loop {
        if !disconnected && group_members(group).is_ok_and(|members| members.is_empty()) {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            // Never signal a list of bare PIDs from an earlier snapshot. This
            // wrapper still pins its own PGID even if the controller died.
            signal_group(group, libc::SIGKILL)?;
            return Err(io::Error::other("group kill did not stop supervisor"));
        }
        std::thread::park_timeout(remaining.min(Duration::from_millis(20)));
    }
}

fn group_members(group: i32) -> io::Result<Vec<i32>> {
    #[cfg(target_os = "macos")]
    {
        Ok(list_macos_processes()
            .into_iter()
            .filter(|info| info.pbi_pgid as i32 == group)
            .map(|info| info.pbi_pid as i32)
            .collect())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let command = if Path::new("/bin/ps").is_file() {
            "/bin/ps"
        } else if Path::new("/usr/bin/ps").is_file() {
            "/usr/bin/ps"
        } else {
            "ps"
        };
        let output = Command::new(command)
            .env("LC_ALL", "C")
            .process_group(0)
            .args(["-ax", "-o", "pid=", "-o", "pgid=", "-o", "stat="])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("process group query failed"));
        }
        let ours = std::process::id() as i32;
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut values = line.split_whitespace();
                let pid = values.next()?.parse().ok()?;
                let pgid = values.next()?.parse::<i32>().ok()?;
                let status = values.next()?;
                (pid != ours && pgid == group && !status.starts_with('Z')).then_some(pid)
            })
            .collect())
    }
}

const MAX_ENV_INSPECT_BYTES: usize = 4 * 1024 * 1024;

#[cfg(target_os = "macos")]
fn list_macos_processes() -> Vec<libc::proc_bsdinfo> {
    const PROC_ALL_PIDS: u32 = 1;
    let self_pid = std::process::id() as i32;
    let bytes = unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, std::ptr::null_mut(), 0) };
    if bytes <= 0 {
        return Vec::new();
    }
    let capacity = (bytes as usize / std::mem::size_of::<i32>()).saturating_add(64);
    let mut pids = vec![0i32; capacity];
    let buf_bytes = (pids.len() * std::mem::size_of::<i32>()) as i32;
    let read_bytes =
        unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, pids.as_mut_ptr().cast(), buf_bytes) };
    if read_bytes <= 0 {
        return Vec::new();
    }
    let count = (read_bytes as usize / std::mem::size_of::<i32>()).min(pids.len());
    let mut out = Vec::with_capacity(count);
    for &pid in &pids[..count] {
        if pid <= 1 || pid == self_pid {
            continue;
        }
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let info_len = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let got = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                info_len,
            )
        };
        if got != info_len {
            continue;
        }
        let info = unsafe { info.assume_init() };
        if info.pbi_status == 5 {
            continue;
        }
        out.push(info);
    }
    out
}

fn list_same_uid_processes() -> Vec<(i32, i32)> {
    let my_uid = unsafe { libc::getuid() };
    #[cfg(target_os = "macos")]
    {
        list_macos_processes()
            .into_iter()
            .filter(|info| info.pbi_uid == my_uid)
            .map(|info| (info.pbi_pid as i32, info.pbi_ppid as i32))
            .collect()
    }
    #[cfg(target_os = "linux")]
    {
        let self_pid = std::process::id() as i32;
        use std::os::unix::fs::MetadataExt;
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(pid) = name.parse::<i32>() else {
                continue;
            };
            if pid <= 1 || pid == self_pid {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.uid() != my_uid {
                continue;
            }
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some((_, tail)) = stat.rsplit_once(')') else {
                continue;
            };
            let mut parts = tail.split_whitespace();
            if parts.next() == Some("Z") {
                continue;
            }
            let Some(ppid) = parts.next().and_then(|s| s.parse::<i32>().ok()) else {
                continue;
            };
            out.push((pid, ppid));
        }
        out
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (my_uid, self_pid);
        Vec::new()
    }
}

fn descendants_deepest_first(root: i32) -> Vec<i32> {
    let procs = list_same_uid_processes();
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    for (pid, ppid) in procs {
        children.entry(ppid).or_default().push(pid);
    }
    let mut visited = HashSet::new();
    visited.insert(root);
    let mut out = Vec::new();
    collect_descendants_post_order(root, &children, &mut visited, &mut out);
    out
}

fn collect_descendants_post_order(
    pid: i32,
    children: &HashMap<i32, Vec<i32>>,
    visited: &mut HashSet<i32>,
    out: &mut Vec<i32>,
) {
    if let Some(kids) = children.get(&pid) {
        for &kid in kids {
            if visited.insert(kid) {
                collect_descendants_post_order(kid, children, visited, out);
                out.push(kid);
            }
        }
    }
}

fn signal_descendants_deepest_first(root: i32) {
    for pid in descendants_deepest_first(root) {
        let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

#[cfg(any(target_os = "macos", test))]
fn parse_procargs2_with_env(buf: &[u8]) -> Option<(Vec<String>, &[u8])> {
    if buf.len() < std::mem::size_of::<i32>() {
        return None;
    }
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if argc < 0 {
        return None;
    }
    let mut pos = std::mem::size_of::<i32>();
    let exec_end = buf[pos..].iter().position(|&b| b == 0)?;
    let exec_path = String::from_utf8_lossy(&buf[pos..pos + exec_end]).into_owned();
    pos += exec_end + 1;
    // Skip NUL alignment padding between exec_path and argv[0]
    while pos < buf.len() && buf[pos] == 0 {
        pos += 1;
    }
    let mut argv = Vec::new();
    for _ in 0..argc {
        let arg_end = buf[pos..].iter().position(|&b| b == 0)?;
        argv.push(String::from_utf8_lossy(&buf[pos..pos + arg_end]).into_owned());
        pos += arg_end + 1;
    }
    if argv.is_empty() && !exec_path.is_empty() {
        argv.push(exec_path);
    }
    Some((argv, &buf[pos..]))
}

#[cfg(any(target_os = "macos", test))]
fn env_tail_has_entry(env_tail: &[u8], target_entry: &[u8]) -> bool {
    let mut pos = 0;
    while pos < env_tail.len() {
        let end = env_tail[pos..]
            .iter()
            .position(|&b| b == 0)
            .map(|rel| pos + rel)
            .unwrap_or(env_tail.len());
        let entry = &env_tail[pos..end];
        if entry.is_empty() {
            break;
        }
        if entry == target_entry {
            return true;
        }
        pos = end + 1;
    }
    false
}

#[cfg(any(target_os = "macos", test))]
fn procargs2_env_has_entry(buf: &[u8], target_entry: &[u8]) -> bool {
    let Some((_, env_tail)) = parse_procargs2_with_env(buf) else {
        return false;
    };
    env_tail_has_entry(env_tail, target_entry)
}

#[cfg(target_os = "macos")]
fn read_macos_procargs2(pid: i32) -> Option<Vec<u8>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: usize = 0;
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size.saturating_add(1024).min(MAX_ENV_INSPECT_BYTES)];
    let mut actual = buf.len();
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buf.as_mut_ptr().cast(),
            &mut actual,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(actual.min(buf.len()));
    Some(buf)
}

fn process_env_has_entry(pid: i32, target_entry: &[u8]) -> bool {
    #[cfg(target_os = "macos")]
    {
        let Some(buf) = read_macos_procargs2(pid) else {
            return false;
        };
        procargs2_env_has_entry(&buf, target_entry)
    }
    #[cfg(target_os = "linux")]
    {
        let Ok(file) = File::open(format!("/proc/{pid}/environ")) else {
            return false;
        };
        let mut buf = Vec::new();
        if file
            .take(MAX_ENV_INSPECT_BYTES as u64)
            .read_to_end(&mut buf)
            .is_err()
        {
            return false;
        }
        buf.split(|&b| b == 0).any(|entry| entry == target_entry)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (pid, target_entry);
        false
    }
}

/// Reads a process's command line without asking for the environment marker.
fn process_cmdline(pid: i32) -> Option<Vec<String>> {
    #[cfg(target_os = "macos")]
    {
        let buf = read_macos_procargs2(pid)?;
        let (argv, _) = parse_procargs2_with_env(&buf)?;
        Some(argv)
    }
    #[cfg(target_os = "linux")]
    {
        let file = File::open(format!("/proc/{pid}/cmdline")).ok()?;
        let mut buf = Vec::new();
        file.take(MAX_ENV_INSPECT_BYTES as u64)
            .read_to_end(&mut buf)
            .ok()?;
        while buf.last() == Some(&0) {
            buf.pop();
        }
        Some(
            buf.split(|&b| b == 0)
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect(),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

fn process_cmdline_if_in_scope(pid: i32, target_entry: &[u8]) -> Option<Vec<String>> {
    #[cfg(target_os = "macos")]
    {
        let buf = read_macos_procargs2(pid)?;
        let (argv, env_tail) = parse_procargs2_with_env(&buf)?;
        env_tail_has_entry(env_tail, target_entry).then_some(argv)
    }
    #[cfg(target_os = "linux")]
    {
        if !process_env_has_entry(pid, target_entry) {
            return None;
        }
        let Ok(file) = File::open(format!("/proc/{pid}/cmdline")) else {
            return Some(Vec::new());
        };
        let mut buf = Vec::new();
        if file
            .take(MAX_ENV_INSPECT_BYTES as u64)
            .read_to_end(&mut buf)
            .is_err()
        {
            return Some(Vec::new());
        }
        while buf.last() == Some(&0) {
            buf.pop();
        }
        if buf.is_empty() {
            return Some(Vec::new());
        }
        Some(
            buf.split(|&b| b == 0)
                .map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect(),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (pid, target_entry);
        None
    }
}

#[cfg(target_os = "macos")]
fn mach_timebase() -> (u128, u128) {
    use std::sync::OnceLock;
    #[repr(C)]
    struct MachTimebaseInfo {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn mach_timebase_info(info: *mut MachTimebaseInfo) -> libc::c_int;
    }
    static TIMEBASE: OnceLock<(u128, u128)> = OnceLock::new();
    *TIMEBASE.get_or_init(|| {
        let mut info = MachTimebaseInfo { numer: 0, denom: 0 };
        let rc = unsafe { mach_timebase_info(&mut info) };
        if rc == 0 && info.denom != 0 {
            return (u128::from(info.numer), u128::from(info.denom));
        }
        (1, 1)
    })
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_stat_cpu_ticks(stat: &str) -> Option<u64> {
    let (_, tail) = stat.rsplit_once(')')?;
    let mut parts = tail.split_whitespace();
    if parts.next() == Some("Z") {
        return None;
    }
    let _ppid = parts.next()?;
    let utime: u64 = parts.nth(9)?.parse().ok()?;
    let stime: u64 = parts.next()?.parse().ok()?;
    Some(utime.saturating_add(stime))
}

fn process_cpu_time(pid: i32) -> Option<Duration> {
    #[cfg(target_os = "macos")]
    {
        let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::zeroed();
        let info_len = std::mem::size_of::<libc::proc_taskinfo>() as i32;
        let got = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                info_len,
            )
        };
        if got != info_len {
            return None;
        }
        let info = unsafe { info.assume_init() };
        let ticks =
            u128::from(info.pti_total_user).saturating_add(u128::from(info.pti_total_system));
        let (numer, denom) = mach_timebase();
        let nanos = ticks.saturating_mul(numer) / denom;
        Some(Duration::from_nanos(nanos.min(u128::from(u64::MAX)) as u64))
    }
    #[cfg(target_os = "linux")]
    {
        use std::sync::OnceLock;
        static CLK_TCK: OnceLock<u128> = OnceLock::new();
        let clk_tck = *CLK_TCK.get_or_init(|| {
            let v = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            if v > 0 {
                v as u128
            } else {
                100
            }
        });
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let ticks = u128::from(parse_linux_stat_cpu_ticks(&stat)?);
        let nanos = ticks.saturating_mul(1_000_000_000) / clk_tck;
        Some(Duration::from_nanos(nanos.min(u128::from(u64::MAX)) as u64))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

fn caller_and_ancestors(procs: &[(i32, i32)]) -> HashSet<i32> {
    let ppid_by_pid: HashMap<i32, i32> = procs.iter().copied().collect();
    let mut protected = HashSet::new();
    protected.insert(std::process::id() as i32);
    let mut cur = unsafe { libc::getppid() };
    while cur > 1 && protected.insert(cur) {
        match ppid_by_pid.get(&cur).copied() {
            Some(ppid) if ppid != cur => cur = ppid,
            _ => break,
        }
    }
    protected
}

/// Returns every same-uid live process carrying `POLYCLAVE_TURN_SCOPE=<marker>`,
/// excluding the caller, its ancestor chain, the turn's own `root_pid` (if
/// provided), and this turn's own long-lived MCP server children (matched by
/// executable and argv). Processes that cannot be inspected are skipped.
pub fn scope_children(marker: &str, root_pid: Option<u32>) -> Vec<ProcessSample> {
    if marker.is_empty() {
        return Vec::new();
    }
    let target = format!("{TURN_SCOPE_ENV}={marker}");
    let target_bytes = target.as_bytes();
    let procs = list_same_uid_processes();
    let protected = caller_and_ancestors(&procs);
    let mut samples = Vec::new();
    for (pid, ppid) in procs {
        if pid <= 1
            || protected.contains(&pid)
            || root_pid.is_some_and(|r| u32::try_from(pid) == Ok(r))
        {
            continue;
        }
        let Some(command_line) = process_cmdline_if_in_scope(pid, target_bytes) else {
            continue;
        };
        if is_turn_mcp_server(&command_line) {
            continue;
        }
        let Some(cpu_time) = process_cpu_time(pid) else {
            continue;
        };
        samples.push(ProcessSample {
            pid: pid as u32,
            ppid: u32::try_from(ppid).unwrap_or(0),
            command_line,
            cpu_time,
        });
    }
    samples
}

/// Returns every live descendant of `root_pid` by the parent-pid tree, without asking
/// for the environment marker.
///
/// A helper that was just forked can be mid-`exec` when the environment is read, and
/// `scope_children` skips such a process; a baseline taken only from marker-readable
/// processes would then miss it, and the next probe would call it new work. Walking the
/// parent-pid tree at capture time sees the process as soon as it exists.
pub fn scope_subtree(root_pid: u32) -> Vec<ProcessSample> {
    let procs = list_same_uid_processes();
    let protected = caller_and_ancestors(&procs);
    let root = i32::try_from(root_pid).unwrap_or(0);
    if root <= 1 {
        return Vec::new();
    }
    let mut children: std::collections::HashMap<i32, Vec<i32>> = std::collections::HashMap::new();
    for (pid, ppid) in &procs {
        children.entry(*ppid).or_default().push(*pid);
    }
    let mut out = Vec::new();
    let mut stack = vec![root];
    let mut seen = std::collections::HashSet::new();
    seen.insert(root);
    while let Some(pid) = stack.pop() {
        for child in children.get(&pid).cloned().unwrap_or_default() {
            if !seen.insert(child) || child <= 1 || protected.contains(&child) {
                continue;
            }
            stack.push(child);
            let command_line = process_cmdline(child).unwrap_or_default();
            let cpu_time = process_cpu_time(child).unwrap_or_default();
            out.push(ProcessSample {
                pid: child as u32,
                ppid: pid as u32,
                command_line,
                cpu_time,
            });
        }
    }
    out
}

/// Kills every same-uid process whose environment carries `POLYCLAVE_TURN_SCOPE=<marker>`,
/// excluding the calling process and its ancestor chain, and returns how many processes were signalled.
pub fn kill_scope(marker: &str) -> usize {
    if marker.is_empty() {
        return 0;
    }
    let target = format!("{TURN_SCOPE_ENV}={marker}");
    let target_bytes = target.as_bytes();
    let procs = list_same_uid_processes();
    let protected = caller_and_ancestors(&procs);
    let mut killed = Vec::new();
    for (pid, _) in procs {
        if pid <= 1 || protected.contains(&pid) {
            continue;
        }
        if process_env_has_entry(pid, target_bytes)
            && unsafe { libc::kill(pid, libc::SIGKILL) } == 0
        {
            killed.push(pid);
        }
    }
    if !killed.is_empty() {
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            let any_alive = killed.iter().any(|&pid| {
                u32::try_from(pid)
                    .ok()
                    .and_then(|p| process_identity(p).ok().flatten())
                    .is_some()
            });
            if !any_alive {
                break;
            }
            std::thread::park_timeout(Duration::from_millis(5));
        }
    }
    killed.len()
}

pub fn boot_epoch() -> io::Result<String> {
    #[cfg(target_os = "macos")]
    {
        let mut tv = libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        let mut len = std::mem::size_of_val(&tv);
        let rc = unsafe {
            libc::sysctlbyname(
                c"kern.boottime".as_ptr(),
                (&mut tv as *mut libc::timeval).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(format!("{}.{:06}", tv.tv_sec, tv.tv_usec))
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|s| s.trim().to_owned())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "unknown Unix boot identity",
    ))
}

pub fn process_identity(pid: u32) -> io::Result<Option<ProcessIdentity>> {
    if pid == 0 || pid > i32::MAX as u32 {
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    let started_at = {
        let mut v = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let len = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                pid as i32,
                libc::PROC_PIDTBSDINFO,
                0,
                v.as_mut_ptr().cast(),
                len,
            )
        };
        if read <= 0 {
            return match io::Error::last_os_error().raw_os_error() {
                Some(0 | libc::ESRCH | libc::ENOENT | libc::EPERM) => Ok(None),
                _ => Err(io::Error::last_os_error()),
            };
        }
        if read != len {
            return Err(io::Error::other("short proc_pidinfo"));
        }
        let v = unsafe { v.assume_init() };
        if v.pbi_status == 5 {
            return Ok(None);
        }
        format!("{}.{:06}", v.pbi_start_tvsec, v.pbi_start_tvusec)
    };
    #[cfg(target_os = "linux")]
    let started_at = {
        let data = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let (_, tail) = data
            .rsplit_once(')')
            .ok_or_else(|| io::Error::other("invalid process stat"))?;
        let mut parts = tail.split_whitespace();
        if parts.next() == Some("Z") {
            return Ok(None);
        }
        parts
            .nth(18)
            .ok_or_else(|| io::Error::other("missing process start"))?
            .to_owned()
    };
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    return Ok(Some(ProcessIdentity { pid, started_at }));
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "unknown Unix process identity",
    ))
}

pub(crate) fn kill_process_tree(id: &ProcessIdentity) -> io::Result<()> {
    if process_identity(id.pid)?.as_ref() == Some(id) {
        signal_group(id.pid as i32, libc::SIGKILL)?;
    }
    Ok(())
}

/// Monotonic start-time sort key for `pid` (microseconds on macOS, ticks on Linux).
pub fn process_start_key(pid: u32) -> Option<u64> {
    let identity = process_identity(pid).ok().flatten()?;
    #[cfg(target_os = "macos")]
    {
        let (secs, usecs) = identity.started_at.split_once('.')?;
        let s: u64 = secs.parse().ok()?;
        let u: u64 = usecs.parse().ok()?;
        Some(s.saturating_mul(1_000_000).saturating_add(u))
    }
    #[cfg(target_os = "linux")]
    {
        identity.started_at.parse::<u64>().ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = identity;
        None
    }
}

/// Result of inspecting a macOS process's IPv4/IPv6 sockets.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkSocketStatus {
    /// Confirmed no socket descriptors, or only non-network, closed, or
    /// unconnected IP sockets.
    NoRelevantSocket,
    /// At least one listening IPv4/IPv6 TCP socket, no active connection, and
    /// all socket descriptors inspected cleanly.
    ListeningTcp,
    /// At least one active IPv4/IPv6 network socket (non-listening, non-closed
    /// TCP, or connected/connecting IPv4/IPv6 socket).
    ActiveTraffic,
    /// Inspection failed, was denied, truncated, exceeded bounds, or encountered
    /// unexpected socket metadata.
    Inconclusive,
}

/// Default per-inspection wall-clock bound for [`inspect_network_sockets`].
#[cfg(target_os = "macos")]
pub const DEFAULT_SOCKET_INSPECT_TIMEOUT: Duration = Duration::from_millis(250);

/// Inspects IPv4/IPv6 sockets owned by `pid` on macOS using native `libproc`
/// descriptor queries (`PROC_PIDLISTFDS` + `PROC_PIDFDSOCKETINFO`), bounded by
/// `deadline` and descriptor count caps.
#[cfg(target_os = "macos")]
pub fn inspect_network_sockets_until(pid: u32, deadline: Instant) -> NetworkSocketStatus {
    if pid == 0 || pid > i32::MAX as u32 {
        return NetworkSocketStatus::Inconclusive;
    }
    macos_inspect_network_sockets_until(pid as i32, deadline)
}

/// Convenience wrapper around [`inspect_network_sockets_until`] using
/// [`DEFAULT_SOCKET_INSPECT_TIMEOUT`].
#[cfg(target_os = "macos")]
pub fn inspect_network_sockets(pid: u32) -> NetworkSocketStatus {
    inspect_network_sockets_until(pid, Instant::now() + DEFAULT_SOCKET_INSPECT_TIMEOUT)
}

/// Returns `true` when `pid` holds a host-visible active IPv4/IPv6 network
/// connection (non-listening TCP or connected UDP socket).
pub fn has_active_network_connection(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        matches!(
            inspect_network_sockets(pid),
            NetworkSocketStatus::ActiveTraffic
        )
    }
    #[cfg(target_os = "linux")]
    {
        linux_has_active_network_connection(pid)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        false
    }
}

/// ABI constants for Darwin `struct socket_fdinfo` (`<sys/proc_info.h>`),
/// verified identically on x86_64 and arm64.
#[cfg(any(target_os = "macos", test))]
mod macos_socket_abi {
    pub const SOCKET_FDINFO_SIZE: usize = 792;
    pub const OFF_SOI_FAMILY: usize = 184;
    pub const OFF_SOI_STATE: usize = 192;
    pub const OFF_SOI_KIND: usize = 256;
    pub const OFF_IN_FPORT: usize = 264;
    pub const OFF_TCP_STATE: usize = 344;

    pub const AF_INET: i32 = 2;
    pub const AF_INET6: i32 = 30;

    pub const SOCKINFO_IN: i32 = 1;
    pub const SOCKINFO_TCP: i32 = 2;

    pub const SOI_S_ISCONNECTED: i16 = 0x0002;
    pub const SOI_S_ISCONNECTING: i16 = 0x0004;

    pub const TSI_S_CLOSED: i32 = 0;
    pub const TSI_S_LISTEN: i32 = 1;
    pub const TSI_S_SYN_SENT: i32 = 2;
    pub const TSI_S_TIME_WAIT: i32 = 10;

    #[cfg(target_os = "macos")]
    pub const PROC_PIDFDSOCKETINFO: i32 = 3;
}

#[cfg(any(target_os = "macos", test))]
fn read_i16_ne(buf: &[u8], offset: usize) -> i16 {
    i16::from_ne_bytes([buf[offset], buf[offset + 1]])
}

#[cfg(any(target_os = "macos", test))]
fn read_i32_ne(buf: &[u8], offset: usize) -> i32 {
    i32::from_ne_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ])
}

#[cfg(any(target_os = "macos", test))]
fn classify_macos_socket_fdinfo(buf: &[u8]) -> NetworkSocketStatus {
    use macos_socket_abi::*;
    if buf.len() != SOCKET_FDINFO_SIZE {
        return NetworkSocketStatus::Inconclusive;
    }
    let family = read_i32_ne(buf, OFF_SOI_FAMILY);
    if family <= 0 {
        return NetworkSocketStatus::Inconclusive;
    }
    if family != AF_INET && family != AF_INET6 {
        return NetworkSocketStatus::NoRelevantSocket;
    }
    let kind = read_i32_ne(buf, OFF_SOI_KIND);
    match kind {
        SOCKINFO_TCP => match read_i32_ne(buf, OFF_TCP_STATE) {
            TSI_S_CLOSED => NetworkSocketStatus::NoRelevantSocket,
            TSI_S_LISTEN => NetworkSocketStatus::ListeningTcp,
            TSI_S_SYN_SENT..=TSI_S_TIME_WAIT => NetworkSocketStatus::ActiveTraffic,
            _ => NetworkSocketStatus::Inconclusive,
        },
        SOCKINFO_IN => {
            let fport = read_i32_ne(buf, OFF_IN_FPORT);
            let soi_state = read_i16_ne(buf, OFF_SOI_STATE);
            if fport != 0 || (soi_state & (SOI_S_ISCONNECTED | SOI_S_ISCONNECTING)) != 0 {
                NetworkSocketStatus::ActiveTraffic
            } else {
                NetworkSocketStatus::NoRelevantSocket
            }
        }
        _ => NetworkSocketStatus::Inconclusive,
    }
}

#[cfg(any(target_os = "macos", test))]
fn inspect_macos_fds_with<F, N>(
    socket_fds: &[i32],
    truncated: bool,
    deadline: Instant,
    mut now: N,
    mut inspect_fd: F,
) -> NetworkSocketStatus
where
    F: FnMut(i32) -> NetworkSocketStatus,
    N: FnMut() -> Instant,
{
    const MAX_SOCKET_FDS: usize = 1024;
    if socket_fds.is_empty() {
        return if truncated {
            NetworkSocketStatus::Inconclusive
        } else {
            NetworkSocketStatus::NoRelevantSocket
        };
    }
    let mut saw_listening = false;
    let mut saw_inconclusive = truncated;
    for (idx, &fd) in socket_fds.iter().enumerate() {
        if idx >= MAX_SOCKET_FDS || now() >= deadline {
            saw_inconclusive = true;
            break;
        }
        match inspect_fd(fd) {
            NetworkSocketStatus::ActiveTraffic => return NetworkSocketStatus::ActiveTraffic,
            NetworkSocketStatus::ListeningTcp => saw_listening = true,
            NetworkSocketStatus::Inconclusive => saw_inconclusive = true,
            NetworkSocketStatus::NoRelevantSocket => {}
        }
    }
    if saw_inconclusive {
        NetworkSocketStatus::Inconclusive
    } else if saw_listening {
        NetworkSocketStatus::ListeningTcp
    } else {
        NetworkSocketStatus::NoRelevantSocket
    }
}

#[cfg(target_os = "macos")]
fn clear_errno() {
    unsafe {
        *libc::__error() = 0;
    }
}

#[cfg(target_os = "macos")]
fn list_macos_socket_fds(pid: i32, deadline: Instant) -> Result<(Vec<i32>, bool), ()> {
    const MAX_LIST_FDS: usize = 16_384;
    const LIST_FDS_SLACK: usize = 64;
    const LIST_FDS_MAX_ATTEMPTS: usize = 2;

    if Instant::now() >= deadline {
        return Err(());
    }
    clear_errno();
    let bytes =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if bytes < 0 {
        return Err(());
    }
    if bytes == 0 {
        return if io::Error::last_os_error().raw_os_error() == Some(0) {
            Ok((Vec::new(), false))
        } else {
            Err(())
        };
    }
    let elem_size = std::mem::size_of::<libc::proc_fdinfo>();
    let hinted = bytes as usize / elem_size;
    if hinted > MAX_LIST_FDS {
        return Err(());
    }
    let mut cap = hinted.saturating_add(LIST_FDS_SLACK).min(MAX_LIST_FDS);
    for attempt in 0..LIST_FDS_MAX_ATTEMPTS {
        if Instant::now() >= deadline {
            return Err(());
        }
        let mut fds = vec![
            libc::proc_fdinfo {
                proc_fd: 0,
                proc_fdtype: 0,
            };
            cap
        ];
        let buf_bytes = (fds.len() * elem_size) as i32;
        clear_errno();
        let got = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDLISTFDS,
                0,
                fds.as_mut_ptr().cast(),
                buf_bytes,
            )
        };
        if got < 0 {
            return Err(());
        }
        if got == 0 {
            return if io::Error::last_os_error().raw_os_error() == Some(0) {
                Ok((Vec::new(), false))
            } else {
                Err(())
            };
        }
        let actual = (got as usize / elem_size).min(fds.len());
        let truncated = actual >= fds.len();
        if truncated && attempt + 1 < LIST_FDS_MAX_ATTEMPTS && cap < MAX_LIST_FDS {
            cap = cap.saturating_mul(2).min(MAX_LIST_FDS);
            continue;
        }
        let socket_fds = fds[..actual]
            .iter()
            .filter(|fd| fd.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
            .map(|fd| fd.proc_fd)
            .collect();
        return Ok((socket_fds, truncated));
    }
    Err(())
}

#[cfg(target_os = "macos")]
fn macos_inspect_single_socket_fd(pid: i32, fd: i32) -> NetworkSocketStatus {
    use macos_socket_abi::{PROC_PIDFDSOCKETINFO, SOCKET_FDINFO_SIZE};

    #[repr(C, align(8))]
    struct SocketFdInfoBuf([u8; SOCKET_FDINFO_SIZE]);

    let mut buf = SocketFdInfoBuf([0u8; SOCKET_FDINFO_SIZE]);
    for _ in 0..2 {
        clear_errno();
        let got = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd,
                PROC_PIDFDSOCKETINFO,
                buf.0.as_mut_ptr().cast(),
                SOCKET_FDINFO_SIZE as i32,
            )
        };
        if got == SOCKET_FDINFO_SIZE as i32 {
            return classify_macos_socket_fdinfo(&buf.0);
        }
        if got <= 0 {
            match io::Error::last_os_error().raw_os_error() {
                // Socket closed or descriptor reused as non-socket between calls.
                Some(libc::EBADF | libc::ENOENT | libc::ENOTSOCK) => {
                    return NetworkSocketStatus::NoRelevantSocket;
                }
                Some(libc::EINTR) => continue,
                _ => return NetworkSocketStatus::Inconclusive,
            }
        }
        return NetworkSocketStatus::Inconclusive;
    }
    NetworkSocketStatus::Inconclusive
}

#[cfg(target_os = "macos")]
fn macos_inspect_network_sockets_until(pid: i32, deadline: Instant) -> NetworkSocketStatus {
    let Ok((socket_fds, truncated)) = list_macos_socket_fds(pid, deadline) else {
        return NetworkSocketStatus::Inconclusive;
    };
    if socket_fds.is_empty() && !truncated {
        return NetworkSocketStatus::NoRelevantSocket;
    }
    inspect_macos_fds_with(&socket_fds, truncated, deadline, Instant::now, |fd| {
        macos_inspect_single_socket_fd(pid, fd)
    })
}

#[cfg(test)]
fn parse_lsof_has_active_inet(stdout: &str) -> bool {
    for line in stdout.lines() {
        if let Some(name) = line.strip_prefix('n') {
            if name.contains("->") {
                return true;
            }
        } else if let Some(state) = line.strip_prefix("TST=") {
            if !matches!(state, "LISTEN" | "CLOSED") {
                return true;
            }
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn linux_has_active_network_connection(pid: u32) -> bool {
    let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    let mut inodes = HashSet::new();
    for entry in entries.flatten() {
        let Ok(target) = std::fs::read_link(entry.path()) else {
            continue;
        };
        let Some(text) = target.to_str() else {
            continue;
        };
        if let Some(rest) = text
            .strip_prefix("socket:[")
            .and_then(|s| s.strip_suffix(']'))
        {
            inodes.insert(rest.to_owned());
        }
    }
    if inodes.is_empty() {
        return false;
    }
    for path in [
        "/proc/net/tcp",
        "/proc/net/tcp6",
        "/proc/net/udp",
        "/proc/net/udp6",
    ] {
        let Ok(contents) = std::fs::read_to_string(path) else {
            continue;
        };
        if parse_proc_net_has_active_socket(&contents, path.contains("tcp"), &inodes) {
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_net_has_active_socket(
    contents: &str,
    is_tcp: bool,
    inodes: &HashSet<String>,
) -> bool {
    for line in contents.lines().skip(1) {
        let mut cols = line.split_whitespace();
        let _sl = cols.next();
        let _local = cols.next();
        let Some(remote) = cols.next() else { continue };
        let Some(state) = cols.next() else { continue };
        // Skip tx/rx, tr/tm, retrnsmt, uid, timeout -> inode is column index 9
        let Some(inode) = cols.nth(5) else { continue };
        if !inodes.contains(inode) {
            continue;
        }
        // TCP LISTEN = 0A, CLOSE = 07; for UDP check non-zero remote port.
        if is_tcp {
            if state != "0A" && state != "07" {
                return true;
            }
        } else if !remote.ends_with(":0000") {
            return true;
        }
    }
    false
}

const SINGLE_STOP_TERM_GRACE: Duration = Duration::from_millis(500);
const SINGLE_STOP_KILL_WAIT: Duration = Duration::from_millis(500);

/// Stops ONLY the single process identified by `identity` without signalling its
/// process group, so the supervisor, CLI, and ACP bridge remain untouched.
///
/// Verifies `process_identity(pid) == Some(identity)` before each signal so a
/// recycled PID is never signalled. Returns `Ok(true)` if the target was
/// signalled, or `Ok(false)` if it had already exited or its identity changed.
pub fn stop_single_process(
    identity: &ProcessIdentity,
    _scope_marker: Option<&str>,
) -> io::Result<bool> {
    let pid = i32::try_from(identity.pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid pid"))?;
    if pid <= 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to signal pid <= 1",
        ));
    }
    let procs = list_same_uid_processes();
    let protected = caller_and_ancestors(&procs);
    if protected.contains(&pid) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "refusing to signal caller or ancestor",
        ));
    }
    if process_identity(identity.pid)?.as_ref() != Some(identity) {
        return Ok(false);
    }
    // Signal ONLY this single pid (positive pid, never -pid / process group).
    if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(false);
        }
        return Err(err);
    }
    let term_deadline = Instant::now() + SINGLE_STOP_TERM_GRACE;
    while Instant::now() < term_deadline {
        if process_identity(identity.pid)?.as_ref() != Some(identity) {
            return Ok(true);
        }
        std::thread::park_timeout(Duration::from_millis(15));
    }
    if process_identity(identity.pid)?.as_ref() != Some(identity) {
        return Ok(true);
    }
    if unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(true);
        }
        return Err(err);
    }
    let kill_deadline = Instant::now() + SINGLE_STOP_KILL_WAIT;
    while Instant::now() < kill_deadline {
        if process_identity(identity.pid)?.as_ref() != Some(identity) {
            break;
        }
        std::thread::park_timeout(Duration::from_millis(15));
    }
    Ok(true)
}

#[cfg(target_os = "macos")]
fn parse_ioreg_hid_idle_secs(stdout: &str) -> Option<u32> {
    for line in stdout.lines() {
        if let Some((_, rhs)) = line.split_once("\"HIDIdleTime\" =") {
            let ns: u64 = rhs.trim().parse().ok()?;
            return Some((ns / 1_000_000_000).min(u64::from(u32::MAX)) as u32);
        }
    }
    None
}

pub fn desktop_idle_secs() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/usr/sbin/ioreg")
            .args(["-c", "IOHIDSystem", "-d", "4"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8(out.stdout).ok()?;
        parse_ioreg_hid_idle_secs(&text)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

#[cfg(all(test, target_os = "macos"))]
mod idle_tests {
    use super::*;

    #[test]
    fn parses_ioreg_hid_idle_time_and_reads_host_idle() {
        let sample = "  | |   \"HIDIdleTime\" = 45000000000\n";
        assert_eq!(parse_ioreg_hid_idle_secs(sample), Some(45));
        assert!(desktop_idle_secs().is_some());
    }
}

#[cfg(test)]
mod managed_child_tests {
    use super::*;

    #[test]
    fn a_reaped_leader_is_not_authority_to_signal_its_old_group() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .process_group(0)
            .spawn()
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(
            drain_owned_group(child).unwrap_err().raw_os_error(),
            Some(libc::ECHILD)
        );
    }

    fn pid_alive(pid: i32) -> bool {
        u32::try_from(pid)
            .ok()
            .and_then(|p| process_identity(p).ok().flatten())
            .is_some()
    }

    struct KillOnDrop(Vec<i32>);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            for &pid in &self.0 {
                let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }

    #[test]
    fn drop_kills_process_group_and_descendant_ignoring_sigterm() {
        let dir = tempfile::tempdir().unwrap();
        let child_pid_file = dir.path().join("child.pid");
        let desc_pid_file = dir.path().join("desc.pid");
        let script = r#"
trap "" TERM
/bin/sh -c 'trap "" TERM; printf "%s\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"; exec sleep 300' _ "$2" &
printf '%s\n' "$$" > "$1.tmp" && mv "$1.tmp" "$1"
wait
"#;
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(script)
            .arg("_")
            .arg(&child_pid_file)
            .arg(&desc_pid_file);
        let mut managed = ManagedChild::spawn(&mut command).unwrap();
        let _stdin = managed.take_stdin();
        let _stdout = managed.take_stdout();

        let deadline = Instant::now() + Duration::from_secs(5);
        while !(child_pid_file.exists() && desc_pid_file.exists()) {
            assert!(Instant::now() < deadline, "test processes did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        let child_pid: i32 = std::fs::read_to_string(&child_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let desc_pid: i32 = std::fs::read_to_string(&desc_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _cleanup = KillOnDrop(vec![child_pid, desc_pid]);
        assert_ne!(child_pid, desc_pid);
        assert!(pid_alive(child_pid));
        assert!(pid_alive(desc_pid));

        drop(managed);

        assert!(
            !pid_alive(child_pid),
            "direct child {child_pid} survived drop"
        );
        assert!(!pid_alive(desc_pid), "descendant {desc_pid} survived drop");
    }

    #[test]
    fn kill_scope_kills_grandchild_that_called_setsid() {
        let dir = tempfile::tempdir().unwrap();
        let grandchild_pid_file = dir.path().join("grandchild.pid");
        let marker = "test-scope-setsid-grandchild";
        let py = r#"
import os, subprocess, sys, time
os.setsid()
p = subprocess.Popen(["/bin/sleep", "30"])
tmp = sys.argv[1] + ".tmp"
with open(tmp, "w") as f:
    f.write(str(p.pid))
os.replace(tmp, sys.argv[1])
p.wait()
"#;
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(r#"python3 -c "$1" "$2" & sleep 30"#)
            .arg("_")
            .arg(py)
            .arg(&grandchild_pid_file)
            .env(super::super::TURN_SCOPE_ENV, marker);
        let mut child = command.spawn().unwrap();
        let _child_guard = KillOnDrop(vec![child.id() as i32]);

        let deadline = Instant::now() + Duration::from_secs(5);
        while !grandchild_pid_file.exists() {
            assert!(Instant::now() < deadline, "grandchild did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        let grandchild_pid: i32 = std::fs::read_to_string(&grandchild_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _grandchild_guard = KillOnDrop(vec![grandchild_pid]);
        assert!(pid_alive(grandchild_pid));

        let killed = super::kill_scope(marker);
        assert!(
            killed >= 1,
            "kill_scope should have signalled at least 1 process"
        );
        let _ = child.wait();
        assert!(
            !pid_alive(grandchild_pid),
            "setsid grandchild {grandchild_pid} survived kill_scope"
        );
    }

    #[cfg(unix)]
    #[test]
    fn kill_scope_keeps_the_caller_and_its_ancestors() {
        let marker = "test-scope-ancestors";
        if std::env::var("POLYCLAVE_TEST_KILL_SCOPE_CHILD").as_deref() == Ok("1") {
            let inherited = std::env::var(super::super::TURN_SCOPE_ENV).unwrap();
            let _ = super::kill_scope(&inherited);
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let gp_pid_file = dir.path().join("grandparent.pid");
        let p_pid_file = dir.path().join("parent.pid");
        let done_file = dir.path().join("done.status");
        let exe = std::env::current_exe().unwrap();

        let script = r#"
printf "%s\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"
/bin/sh -c '
  printf "%s\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"
  POLYCLAVE_TEST_KILL_SCOPE_CHILD=1 "$2" kill_scope_keeps_the_caller_and_its_ancestors --nocapture >/dev/null 2>&1
  rc=$?
  printf "%s\n" "$rc" > "$3.tmp" && mv "$3.tmp" "$3"
  exec sleep 30
' _ "$2" "$3" "$4"
"#;
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(script)
            .arg("_")
            .arg(&gp_pid_file)
            .arg(&p_pid_file)
            .arg(&exe)
            .arg(&done_file)
            .env(super::super::TURN_SCOPE_ENV, marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut gp = command.spawn().unwrap();
        let gp_spawn_pid = gp.id() as i32;
        let _gp_guard = KillOnDrop(vec![gp_spawn_pid]);

        let deadline = Instant::now() + Duration::from_secs(10);
        while !(gp_pid_file.exists() && p_pid_file.exists() && done_file.exists()) {
            if let Ok(Some(status)) = gp.try_wait() {
                panic!("grandparent exited early with {status}");
            }
            assert!(Instant::now() < deadline, "ancestor chain test timed out");
            std::thread::sleep(Duration::from_millis(10));
        }

        let gp_pid: i32 = std::fs::read_to_string(&gp_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let p_pid: i32 = std::fs::read_to_string(&p_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _cleanup = KillOnDrop(vec![gp_pid, p_pid]);

        let child_rc = std::fs::read_to_string(&done_file).unwrap();
        assert_eq!(
            child_rc.trim(),
            "0",
            "child should exit cleanly after kill_and_wait"
        );
        assert!(pid_alive(gp_pid), "grandparent {gp_pid} was killed");
        assert!(pid_alive(p_pid), "parent {p_pid} was killed");
        let _ = gp.kill();
        let _ = gp.wait();
    }

    #[test]
    fn dropping_one_scoped_child_does_not_kill_its_sibling() {
        // A bridge and a Worker both inherit the same turn marker. When one of them
        // tears its own child down it must not sweep the shared scope, or the other
        // child dies with it — the bug that stalled the acp bridge tests whenever a
        // Worker ran the suite.
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("sibling.pid");
        let marker = "test-scope-shared-sibling";
        let script = r#"printf "%s\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"; exec sleep 30"#;

        let mut sibling_command = Command::new("/bin/sh");
        sibling_command
            .arg("-c")
            .arg(script)
            .arg("_")
            .arg(&pid_file)
            .env(super::super::TURN_SCOPE_ENV, marker);
        let mut sibling =
            super::super::ManagedChild::spawn_scoped(&mut sibling_command, marker).unwrap();

        let mut doomed_command = Command::new("/bin/sleep");
        doomed_command
            .arg("30")
            .env(super::super::TURN_SCOPE_ENV, marker);
        let mut doomed =
            super::super::ManagedChild::spawn_scoped(&mut doomed_command, marker).unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        while !pid_file.exists() {
            assert!(Instant::now() < deadline, "sibling did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        let sibling_pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _guard = KillOnDrop(vec![sibling_pid]);

        doomed.kill_and_wait();
        assert!(
            pid_alive(sibling_pid),
            "sibling {sibling_pid} sharing the marker was killed by another child's teardown"
        );
        sibling.kill_and_wait();
        assert!(
            !pid_alive(sibling_pid),
            "sibling should die with its own teardown"
        );
    }

    #[test]
    fn kill_scope_leaves_process_with_different_marker_alive() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("other.pid");
        let target_marker = "test-scope-target";
        let other_marker = "test-scope-other";
        let script = r#"printf "%s\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"; exec sleep 30"#;
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(script)
            .arg("_")
            .arg(&pid_file)
            .env(super::super::TURN_SCOPE_ENV, other_marker);
        let mut other = command.spawn().unwrap();
        let other_pid = other.id() as i32;
        let _cleanup = KillOnDrop(vec![other_pid]);

        let deadline = Instant::now() + Duration::from_secs(5);
        while !pid_file.exists() {
            assert!(Instant::now() < deadline, "unrelated process did not start");
            std::thread::sleep(Duration::from_millis(10));
        }

        let killed = super::kill_scope(target_marker);
        assert_eq!(killed, 0);
        assert!(
            pid_alive(other_pid),
            "process with different marker {other_pid} was killed"
        );
        let _ = other.kill();
        let _ = other.wait();
    }

    #[test]
    fn procargs2_parser_matches_exact_env_entry_and_ignores_argv() {
        let mut buf = Vec::new();
        let marker = "scope-123";
        let target = format!("{TURN_SCOPE_ENV}={marker}");
        // argc = 2: argv[0]="grep", argv[1]="POLYCLAVE_TURN_SCOPE=scope-123"
        buf.extend_from_slice(&2i32.to_ne_bytes());
        buf.extend_from_slice(b"/usr/bin/grep\0\0\0");
        buf.extend_from_slice(b"grep\0");
        buf.extend_from_slice(target.as_bytes());
        buf.push(0);
        // env: only unrelated + prefix-extended marker
        buf.extend_from_slice(b"PATH=/usr/bin\0");
        buf.extend_from_slice(format!("{TURN_SCOPE_ENV}={marker}-extra\0").as_bytes());
        buf.push(0);
        assert!(!super::procargs2_env_has_entry(&buf, target.as_bytes()));

        // Now append the exact env entry before the terminator
        buf.pop();
        buf.extend_from_slice(target.as_bytes());
        buf.extend_from_slice(b"\0\0");
        assert!(super::procargs2_env_has_entry(&buf, target.as_bytes()));
    }

    #[test]
    fn parse_procargs2_extracts_argv_and_env() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&2i32.to_ne_bytes());
        buf.extend_from_slice(b"/usr/local/bin/polyclaved\0\0");
        buf.extend_from_slice(b"polyclaved\0");
        buf.extend_from_slice(b"mcp-lead\0");
        buf.extend_from_slice(b"POLYCLAVE_TURN_SCOPE=scope-abc\0\0");
        let (argv, env_tail) = super::parse_procargs2_with_env(&buf).unwrap();
        assert_eq!(argv, vec!["polyclaved", "mcp-lead"]);
        assert!(super::env_tail_has_entry(
            env_tail,
            b"POLYCLAVE_TURN_SCOPE=scope-abc"
        ));
    }

    #[test]
    fn parse_linux_stat_cpu_ticks_extracts_utime_plus_stime() {
        let sample = "42 (my (proc)) S 1 42 42 0 -1 4194304 10 0 0 0 123 45 0 0 20 0 1 0 999 0 0";
        assert_eq!(super::parse_linux_stat_cpu_ticks(sample), Some(168));
        let zombie = "42 (proc) Z 1 42 42 0 -1 0 0 0 0 0 50 10 0 0 20 0 1 0 999 0 0";
        assert_eq!(super::parse_linux_stat_cpu_ticks(zombie), None);
    }

    #[cfg(unix)]
    #[test]
    fn scope_children_reports_a_running_command() {
        // The turn's root process is excluded; its grandchild (`sleep 30`) is reported.
        let marker = "test-scope-children-running-cmd";
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("grandchild.pid");
        let mut root = Command::new("/bin/sh")
            .arg("-c")
            .arg(r#"/bin/sleep 30 & echo "$!" > "$1.tmp" && mv "$1.tmp" "$1" && wait"#)
            .arg("_")
            .arg(&pid_file)
            .env(super::super::TURN_SCOPE_ENV, marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let root_pid = root.id();
        let _root_guard = KillOnDrop(vec![root_pid as i32]);

        let deadline = Instant::now() + Duration::from_secs(5);
        let grandchild_pid: u32 = loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file)
                .ok()
                .and_then(|raw| raw.trim().parse::<u32>().ok())
            {
                break pid;
            }
            assert!(
                Instant::now() < deadline,
                "root did not record grandchild sleep pid"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        let _grandchild_guard = KillOnDrop(vec![grandchild_pid as i32]);

        let found = loop {
            let samples = super::scope_children(marker, Some(root_pid));
            assert!(
                !samples.iter().any(|s| s.pid == root_pid),
                "turn root {root_pid} must be excluded from scope_children"
            );
            if let Some(sample) = samples.into_iter().find(|s| s.pid == grandchild_pid) {
                break sample;
            }
            assert!(
                Instant::now() < deadline,
                "scope_children did not report running grandchild sleep command"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(found.pid, grandchild_pid);
        assert_eq!(found.ppid, root_pid);
        assert!(
            found.command_line.iter().any(|arg| arg.contains("sleep")),
            "expected sleep in command_line, got {:?}",
            found.command_line
        );

        unsafe {
            libc::kill(grandchild_pid as i32, libc::SIGKILL);
        }
        let _ = root.kill();
        let _ = root.wait();
        let after = super::scope_children(marker, Some(root_pid));
        assert!(
            !after.iter().any(|s| s.pid == grandchild_pid),
            "exited grandchild {grandchild_pid} should no longer be reported"
        );
    }

    #[cfg(unix)]
    #[test]
    fn scope_children_reports_nothing_when_the_scope_is_only_the_root() {
        let marker = "test-scope-children-only-root";
        let mut root = Command::new("/bin/sleep")
            .arg("30")
            .env(super::super::TURN_SCOPE_ENV, marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let root_pid = root.id();
        let _guard = KillOnDrop(vec![root_pid as i32]);

        // Confirm the process is visible when root_pid is not excluded, then
        // verify it is excluded when passed as root_pid.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if super::scope_children(marker, None)
                .iter()
                .any(|s| s.pid == root_pid)
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "root process did not appear in scope"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let samples = super::scope_children(marker, Some(root_pid));
        assert!(
            samples.is_empty(),
            "scope_children must return empty when only the root is running, got {samples:?}"
        );

        let _ = root.kill();
        let _ = root.wait();
    }

    #[cfg(unix)]
    #[test]
    fn scope_children_excludes_the_turn_owner_and_its_ancestors() {
        let marker = "test-scope-children-ancestors";
        if std::env::var("POLYCLAVE_TEST_SCOPE_CHILDREN_OWNER").as_deref() == Ok("1") {
            let inherited = std::env::var(super::super::TURN_SCOPE_ENV).unwrap();
            let samples = super::scope_children(&inherited, None);
            assert!(
                samples.is_empty(),
                "caller and its ancestors must be excluded, got {samples:?}"
            );
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let done_file = dir.path().join("done.status");
        let exe = std::env::current_exe().unwrap();
        let script = r#"
/bin/sh -c '
  POLYCLAVE_TEST_SCOPE_CHILDREN_OWNER=1 "$1" scope_children_excludes_the_turn_owner_and_its_ancestors --nocapture >/dev/null 2>&1
  rc=$?
  printf "%s\n" "$rc" > "$2.tmp" && mv "$2.tmp" "$2"
' _ "$1" "$2"
"#;
        let mut gp = Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .arg("_")
            .arg(&exe)
            .arg(&done_file)
            .env(super::super::TURN_SCOPE_ENV, marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _gp_guard = KillOnDrop(vec![gp.id() as i32]);
        let status = gp.wait().unwrap();
        assert!(status.success(), "grandparent exited with {status}");
        let child_rc = std::fs::read_to_string(&done_file).unwrap();
        assert_eq!(child_rc.trim(), "0");
    }

    #[cfg(unix)]
    #[test]
    fn scope_children_excludes_a_long_lived_mcp_child() {
        let marker = "test-scope-children-mcp-excluded";
        let dir = tempfile::tempdir().unwrap();
        let mcp_bin = dir.path().join("polyclaved");
        std::os::unix::fs::symlink("/bin/cat", &mcp_bin).unwrap();
        std::fs::write(dir.path().join("mcp-lead"), b"").unwrap();

        let mut child = Command::new(&mcp_bin)
            .current_dir(dir.path())
            .arg("mcp-lead")
            .arg("-")
            .env(super::super::TURN_SCOPE_ENV, marker)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let child_pid = child.id();
        let _guard = KillOnDrop(vec![child_pid as i32]);

        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        stdin.write_all(b"ping\n").unwrap();
        stdin.flush().unwrap();
        let mut ack = [0u8; 5];
        stdout.read_exact(&mut ack).unwrap();
        assert_eq!(&ack, b"ping\n");

        let samples = super::scope_children(marker, None);
        assert!(
            !samples.iter().any(|s| s.pid == child_pid),
            "long-lived MCP server child {child_pid} must be excluded, got {samples:?}"
        );

        drop(stdin);
        let status = child.wait().unwrap();
        assert!(status.success());
    }

    #[cfg(unix)]
    #[test]
    fn tree_cpu_time_grows_while_a_child_burns_cpu() {
        let marker = "test-scope-tree-cpu-grows";
        let dir = tempfile::tempdir().unwrap();
        let stop_file = dir.path().join("stop");
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(r#"while [ ! -f "$1" ]; do :; done"#)
            .arg("_")
            .arg(&stop_file)
            .env(super::super::TURN_SCOPE_ENV, marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _guard = KillOnDrop(vec![child.id() as i32]);

        let deadline = Instant::now() + Duration::from_secs(10);
        let initial = super::super::tree_cpu_time(&super::scope_children(marker, None));
        let mut prev = initial;
        let mut grew = false;
        while Instant::now() < deadline {
            let current = super::super::tree_cpu_time(&super::scope_children(marker, None));
            if current > initial {
                assert!(
                    current >= prev,
                    "tree_cpu_time must be monotonic while child runs"
                );
                grew = true;
                break;
            }
            prev = current;
            std::thread::yield_now();
        }
        std::fs::write(&stop_file, b"stop").unwrap();
        let status = child.wait().unwrap();
        assert!(status.success());
        assert!(grew, "tree_cpu_time did not grow while child burned CPU");

        let after_one = super::super::tree_cpu_time(&super::scope_children(marker, None));
        let after_two = super::super::tree_cpu_time(&super::scope_children(marker, None));
        assert_eq!(after_one, Duration::ZERO);
        assert_eq!(after_two, Duration::ZERO);
    }

    #[cfg(unix)]
    #[test]
    fn scope_children_and_tree_cpu_time_return_empty_for_unknown_marker() {
        assert!(super::scope_children("test-scope-unknown-marker-xyz", None).is_empty());
        assert!(super::scope_children("", None).is_empty());
        assert_eq!(super::super::tree_cpu_time(&[]), Duration::ZERO);
    }

    #[cfg(unix)]
    #[test]
    fn kill_and_wait_child_reaps_the_child_when_the_group_signal_is_refused() {
        // A refused group signal must not leave a live child behind: the child is
        // the fallback, and it is reaped within the bound rather than waited on.
        let mut child = Command::new("/bin/sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let _guard = KillOnDrop(vec![pid]);

        let mut reports = Vec::new();
        let start = Instant::now();
        let mut killed_child = false;
        super::kill_and_wait_child_with(
            &mut child,
            true,
            Duration::from_secs(5),
            |_, _| Err(io::Error::from_raw_os_error(libc::EPERM)),
            |child| {
                killed_child = true;
                child.kill()
            },
            |msg| reports.push(msg.to_owned()),
        );
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "kill_and_wait_child_with took too long on EPERM: {:?}",
            start.elapsed()
        );
        assert!(killed_child, "the child must still be killed on its own");
        assert!(
            reports
                .iter()
                .any(|msg| msg.contains("signal_group refused") && msg.contains(&pid.to_string())),
            "expected a report naming the refused group signal for pid {pid}, got {reports:?}"
        );
        assert!(
            child.try_wait().unwrap().is_some(),
            "the child must be reaped, not left as a zombie"
        );

        let mut reports = Vec::new();
        let start = Instant::now();
        super::kill_and_wait_child_with(
            &mut child,
            false,
            Duration::from_secs(5),
            |_, _| Ok(()),
            |_| Err(io::Error::from_raw_os_error(libc::EPERM)),
            |msg| reports.push(msg.to_owned()),
        );
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "kill_and_wait_child_with(isolated=false) took too long on EPERM: {:?}",
            start.elapsed()
        );
        assert_eq!(reports.len(), 1, "expected 1 report line, got {reports:?}");
        assert!(reports[0].contains(&pid.to_string()), "{reports:?}");
    }

    #[cfg(unix)]
    #[test]
    fn kill_tree_returns_immediately_on_eperm_and_reports_it() {
        let mut child = Command::new("/bin/sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let _guard = KillOnDrop(vec![pid]);

        let mut reports = Vec::new();
        super::kill_tree_with(
            &mut child,
            true,
            |_, _| Err(io::Error::from_raw_os_error(libc::EPERM)),
            |_| panic!("should not call kill_child after signal_group EPERM"),
            |msg| reports.push(msg.to_owned()),
        );
        assert_eq!(reports.len(), 1, "expected 1 report line, got {reports:?}");
        assert!(reports[0].contains(&pid.to_string()), "{reports:?}");
    }

    #[cfg(unix)]
    #[test]
    fn wait_for_exit_without_reaping_times_out_within_bound_and_reports_it() {
        let mut child = Command::new("/bin/sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let _guard = KillOnDrop(vec![pid]);

        let mut reports = Vec::new();
        let start = Instant::now();
        super::kill_and_wait_child_with(
            &mut child,
            true,
            Duration::from_millis(30),
            |_, _| Ok(()),
            |_| Ok(()),
            |msg| reports.push(msg.to_owned()),
        );
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "bounded wait exceeded 1s: {elapsed:?}"
        );
        assert!(
            reports
                .iter()
                .any(|msg| msg.contains("timed out waiting") && msg.contains(&pid.to_string())),
            "expected a timeout report naming pid {pid}, got {reports:?}"
        );
        assert!(
            !reports.iter().any(|msg| msg.contains("unbounded")),
            "no report should claim an unbounded wait: {reports:?}"
        );
    }

    #[test]
    fn parse_lsof_detects_active_inet_and_ignores_listen_only() {
        let listen_only = "p123\nf4\nn*:8080\nTST=LISTEN\n";
        assert!(!super::parse_lsof_has_active_inet(listen_only));

        let closed_only = "p123\nf4\nn127.0.0.1:5000\nTST=CLOSED\n";
        assert!(!super::parse_lsof_has_active_inet(closed_only));

        let established = "p123\nf5\nn127.0.0.1:51234->93.184.216.34:443\nTST=ESTABLISHED\n";
        assert!(super::parse_lsof_has_active_inet(established));

        let syn_sent = "p123\nf6\nn127.0.0.1:51235\nTST=SYN_SENT\n";
        assert!(super::parse_lsof_has_active_inet(syn_sent));
    }

    #[test]
    fn parse_proc_net_detects_active_tcp_and_connected_udp() {
        let inodes: std::collections::HashSet<String> =
            ["1001".into(), "2002".into()].into_iter().collect();

        let tcp_listen_only = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1001 1 0
";
        assert!(!super::parse_proc_net_has_active_socket(
            tcp_listen_only,
            true,
            &inodes
        ));

        let tcp_established = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:C350 22D8B85D:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 1001 1 0
";
        assert!(super::parse_proc_net_has_active_socket(
            tcp_established,
            true,
            &inodes
        ));

        let udp_unconnected = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 2002 2 0
";
        assert!(!super::parse_proc_net_has_active_socket(
            udp_unconnected,
            false,
            &inodes
        ));

        let udp_connected = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:C351 08080808:0035 01 00000000:00000000 00:00000000 00000000  1000        0 2002 2 0
";
        assert!(super::parse_proc_net_has_active_socket(
            udp_connected,
            false,
            &inodes
        ));
    }

    fn make_socket_fdinfo(
        family: i32,
        kind: i32,
        soi_state: i16,
        fport: i32,
        tcp_state: i32,
    ) -> Vec<u8> {
        use super::macos_socket_abi::*;
        let mut buf = vec![0u8; SOCKET_FDINFO_SIZE];
        buf[OFF_SOI_FAMILY..OFF_SOI_FAMILY + 4].copy_from_slice(&family.to_ne_bytes());
        buf[OFF_SOI_STATE..OFF_SOI_STATE + 2].copy_from_slice(&soi_state.to_ne_bytes());
        buf[OFF_SOI_KIND..OFF_SOI_KIND + 4].copy_from_slice(&kind.to_ne_bytes());
        buf[OFF_IN_FPORT..OFF_IN_FPORT + 4].copy_from_slice(&fport.to_ne_bytes());
        buf[OFF_TCP_STATE..OFF_TCP_STATE + 4].copy_from_slice(&tcp_state.to_ne_bytes());
        buf
    }

    #[test]
    fn classify_macos_socket_fdinfo_distinguishes_active_listening_non_network_and_malformed() {
        use super::macos_socket_abi::*;
        use super::{classify_macos_socket_fdinfo, NetworkSocketStatus};

        for family in [AF_INET, AF_INET6] {
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(
                    family,
                    SOCKINFO_TCP,
                    0,
                    0,
                    TSI_S_CLOSED
                )),
                NetworkSocketStatus::NoRelevantSocket
            );
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(
                    family,
                    SOCKINFO_TCP,
                    0,
                    0,
                    TSI_S_LISTEN
                )),
                NetworkSocketStatus::ListeningTcp
            );
            for state in TSI_S_SYN_SENT..=TSI_S_TIME_WAIT {
                assert_eq!(
                    classify_macos_socket_fdinfo(&make_socket_fdinfo(
                        family,
                        SOCKINFO_TCP,
                        0,
                        0,
                        state
                    )),
                    NetworkSocketStatus::ActiveTraffic,
                    "family={family} tcp_state={state}"
                );
            }
            // Reserved or invalid TCP states are inconclusive.
            for bad_state in [-1, 11, 99] {
                assert_eq!(
                    classify_macos_socket_fdinfo(&make_socket_fdinfo(
                        family,
                        SOCKINFO_TCP,
                        0,
                        0,
                        bad_state
                    )),
                    NetworkSocketStatus::Inconclusive
                );
            }
            // Unconnected UDP / IN socket is not active traffic.
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(family, SOCKINFO_IN, 0, 0, 0)),
                NetworkSocketStatus::NoRelevantSocket
            );
            // Connected / connecting UDP / IN socket is active traffic.
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(family, SOCKINFO_IN, 0, 443, 0)),
                NetworkSocketStatus::ActiveTraffic
            );
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(
                    family,
                    SOCKINFO_IN,
                    SOI_S_ISCONNECTED,
                    0,
                    0
                )),
                NetworkSocketStatus::ActiveTraffic
            );
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(
                    family,
                    SOCKINFO_IN,
                    SOI_S_ISCONNECTING,
                    0,
                    0
                )),
                NetworkSocketStatus::ActiveTraffic
            );
            // Unknown socket kind for AF_INET / AF_INET6 is inconclusive.
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(family, 0, 0, 0, 0)),
                NetworkSocketStatus::Inconclusive
            );
            assert_eq!(
                classify_macos_socket_fdinfo(&make_socket_fdinfo(family, 99, 0, 0, 0)),
                NetworkSocketStatus::Inconclusive
            );
        }

        // Ordinary non-network sockets (even connected AF_UNIX socketpair) are not active traffic.
        const AF_UNIX_VAL: i32 = 1;
        const AF_ROUTE_VAL: i32 = 17;
        const AF_SYSTEM_VAL: i32 = 32;
        assert_eq!(
            classify_macos_socket_fdinfo(&make_socket_fdinfo(
                AF_UNIX_VAL,
                3,
                SOI_S_ISCONNECTED,
                58414,
                0
            )),
            NetworkSocketStatus::NoRelevantSocket
        );
        assert_eq!(
            classify_macos_socket_fdinfo(&make_socket_fdinfo(AF_ROUTE_VAL, 0, 0, 0, 0)),
            NetworkSocketStatus::NoRelevantSocket
        );
        assert_eq!(
            classify_macos_socket_fdinfo(&make_socket_fdinfo(AF_SYSTEM_VAL, 6, 0, 0, 0)),
            NetworkSocketStatus::NoRelevantSocket
        );

        // Zeroed/negative family or wrong buffer length is inconclusive.
        assert_eq!(
            classify_macos_socket_fdinfo(&make_socket_fdinfo(0, 0, 0, 0, 0)),
            NetworkSocketStatus::Inconclusive
        );
        assert_eq!(
            classify_macos_socket_fdinfo(&make_socket_fdinfo(-1, 0, 0, 0, 0)),
            NetworkSocketStatus::Inconclusive
        );
        assert_eq!(
            classify_macos_socket_fdinfo(&[]),
            NetworkSocketStatus::Inconclusive
        );
        assert_eq!(
            classify_macos_socket_fdinfo(&vec![0u8; SOCKET_FDINFO_SIZE - 1]),
            NetworkSocketStatus::Inconclusive
        );
        assert_eq!(
            classify_macos_socket_fdinfo(&vec![0u8; SOCKET_FDINFO_SIZE + 1]),
            NetworkSocketStatus::Inconclusive
        );
    }

    #[test]
    fn inspect_macos_fds_with_enforces_precedence_and_bounds() {
        use super::{inspect_macos_fds_with, NetworkSocketStatus};

        let base = Instant::now();
        let future = base + Duration::from_secs(10);

        // Cheap no-socket path: callback is never invoked.
        let mut calls = 0usize;
        assert_eq!(
            inspect_macos_fds_with(
                &[],
                false,
                future,
                || base,
                |_| {
                    calls += 1;
                    NetworkSocketStatus::ActiveTraffic
                }
            ),
            NetworkSocketStatus::NoRelevantSocket
        );
        assert_eq!(calls, 0);

        // Truncated empty list is inconclusive.
        assert_eq!(
            inspect_macos_fds_with(
                &[],
                true,
                future,
                || base,
                |_| {
                    calls += 1;
                    NetworkSocketStatus::NoRelevantSocket
                }
            ),
            NetworkSocketStatus::Inconclusive
        );
        assert_eq!(calls, 0);

        // Listening + non-network => ListeningTcp.
        assert_eq!(
            inspect_macos_fds_with(
                &[1, 2],
                false,
                future,
                || base,
                |fd| match fd {
                    1 => NetworkSocketStatus::ListeningTcp,
                    _ => NetworkSocketStatus::NoRelevantSocket,
                }
            ),
            NetworkSocketStatus::ListeningTcp
        );

        // Listening + inconclusive => Inconclusive.
        assert_eq!(
            inspect_macos_fds_with(
                &[1, 2],
                false,
                future,
                || base,
                |fd| match fd {
                    1 => NetworkSocketStatus::ListeningTcp,
                    _ => NetworkSocketStatus::Inconclusive,
                }
            ),
            NetworkSocketStatus::Inconclusive
        );

        // ActiveTraffic beats ListeningTcp and Inconclusive and short-circuits.
        let mut seen = Vec::new();
        assert_eq!(
            inspect_macos_fds_with(
                &[1, 2, 3, 4],
                true,
                future,
                || base,
                |fd| {
                    seen.push(fd);
                    match fd {
                        1 => NetworkSocketStatus::ListeningTcp,
                        2 => NetworkSocketStatus::Inconclusive,
                        3 => NetworkSocketStatus::ActiveTraffic,
                        _ => NetworkSocketStatus::NoRelevantSocket,
                    }
                }
            ),
            NetworkSocketStatus::ActiveTraffic
        );
        assert_eq!(seen, vec![1, 2, 3]);

        // Truncated list with only NoRelevantSocket is inconclusive.
        assert_eq!(
            inspect_macos_fds_with(
                &[1],
                true,
                future,
                || base,
                |_| NetworkSocketStatus::NoRelevantSocket
            ),
            NetworkSocketStatus::Inconclusive
        );

        // Expired deadline before first fd never calls inspector.
        let mut called = false;
        assert_eq!(
            inspect_macos_fds_with(
                &[1, 2],
                false,
                base,
                || base,
                |_| {
                    called = true;
                    NetworkSocketStatus::NoRelevantSocket
                }
            ),
            NetworkSocketStatus::Inconclusive
        );
        assert!(!called);

        // Deadline expiring mid-scan after ListeningTcp returns Inconclusive.
        let mut ticks = 0usize;
        assert_eq!(
            inspect_macos_fds_with(
                &[1, 2],
                false,
                future,
                || {
                    ticks += 1;
                    if ticks == 1 {
                        base
                    } else {
                        future
                    }
                },
                |_| NetworkSocketStatus::ListeningTcp
            ),
            NetworkSocketStatus::Inconclusive
        );

        // FD count bound stops at 1024 and reports Inconclusive when not ActiveTraffic.
        let many: Vec<i32> = (0..1025).collect();
        let mut inspected = 0usize;
        assert_eq!(
            inspect_macos_fds_with(
                &many,
                false,
                future,
                || base,
                |_| {
                    inspected += 1;
                    NetworkSocketStatus::NoRelevantSocket
                }
            ),
            NetworkSocketStatus::Inconclusive
        );
        assert_eq!(inspected, 1024);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_inspect_network_sockets_distinguishes_live_sockets() {
        use super::{
            has_active_network_connection, inspect_network_sockets, inspect_network_sockets_until,
            NetworkSocketStatus,
        };
        use std::io::{BufRead, BufReader};

        // Invalid and privileged PIDs.
        assert_eq!(
            inspect_network_sockets(0),
            NetworkSocketStatus::Inconclusive
        );
        assert!(!has_active_network_connection(0));
        assert_eq!(
            inspect_network_sockets(u32::MAX),
            NetworkSocketStatus::Inconclusive
        );
        assert_eq!(
            inspect_network_sockets(1),
            NetworkSocketStatus::Inconclusive
        );
        assert!(!has_active_network_connection(1));

        // Already-expired deadline is bounded and inconclusive.
        assert_eq!(
            inspect_network_sockets_until(std::process::id(), Instant::now()),
            NetworkSocketStatus::Inconclusive
        );

        // Exited and reaped child is inconclusive.
        let mut exited = Command::new("/usr/bin/true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let exited_pid = exited.id();
        assert!(exited.wait().unwrap().success());
        assert_eq!(
            inspect_network_sockets(exited_pid),
            NetworkSocketStatus::Inconclusive
        );
        assert!(!has_active_network_connection(exited_pid));

        // Synchronized helper child stepping through socket states with no fixed sleeps.
        let py = r#"
import socket, sys
def sync(label):
    sys.stdout.write(label + "\n")
    sys.stdout.flush()
    if not sys.stdin.readline():
        sys.exit(0)

sync("none")

sp = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
sync("unix")
sp[0].close()
sp[1].close()

u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
u.bind(("127.0.0.1", 0))
sync("udp4")
u.close()

t4 = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
t4.bind(("127.0.0.1", 0))
t4.listen(1)
sync("tcp4_listen")
t4.close()

t6 = socket.socket(socket.AF_INET6, socket.SOCK_STREAM)
t6.bind(("::1", 0))
t6.listen(1)
sync("tcp6_listen")
t6.close()
"#;
        let mut child = Command::new("/usr/bin/python3")
            .args(["-u", "-c", py])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let _guard = KillOnDrop(vec![pid as i32]);
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());

        let expected = [
            ("none", NetworkSocketStatus::NoRelevantSocket),
            ("unix", NetworkSocketStatus::NoRelevantSocket),
            ("udp4", NetworkSocketStatus::NoRelevantSocket),
            ("tcp4_listen", NetworkSocketStatus::ListeningTcp),
            ("tcp6_listen", NetworkSocketStatus::ListeningTcp),
        ];
        for (label, want) in expected {
            let mut line = String::new();
            stdout.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), label);
            let got = inspect_network_sockets(pid);
            assert_eq!(got, want, "phase={label}");
            assert!(
                !has_active_network_connection(pid),
                "phase={label} must not count as active traffic"
            );
            stdin.write_all(b"next\n").unwrap();
            stdin.flush().unwrap();
        }
        drop(stdin);
        let status = child.wait().unwrap();
        assert!(status.success(), "helper exited with {status}");
    }
}
