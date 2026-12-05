use super::{wrapper_arguments, Pipes, ProcessIdentity, SpawnSpec, TURN_SCOPE_ENV};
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
            if let Ok(pid) = i32::try_from(child.id()) {
                signal_descendants_deepest_first(pid);
                if self.isolated_group {
                    let _ = signal_group(pid, libc::SIGKILL);
                }
            }
            let _ = child.kill();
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

fn wait_for_exit_without_reaping(pid: i32) {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    loop {
        let rc = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if rc == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            break;
        }
    }
}

fn wait_for_group_gone(pgid: i32) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if unsafe { libc::kill(-pgid, 0) } != 0
            && io::Error::last_os_error().raw_os_error() != Some(libc::EINTR)
        {
            break;
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::park_timeout(Duration::from_millis(10));
    }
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
        let status = self.0.as_mut().expect("running command").try_wait()?;
        if status.is_some() {
            self.0 = None;
        }
        Ok(status)
    }
}

impl Drop for CommandTree {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = signal_group(child.id() as i32, libc::SIGKILL);
            let _ = child.wait();
        }
    }
}

pub(crate) struct Process {
    child: Option<Child>,
    scope: Option<String>,
}

impl Process {
    pub(crate) fn pid(&self) -> u32 {
        self.child.as_ref().expect("running supervisor").id()
    }

    pub(crate) fn cancel(&mut self) -> io::Result<()> {
        // Closing the control pipe drives the wrapper's TERM/KILL path.
        Ok(())
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<i32>> {
        let status = self
            .child
            .as_mut()
            .ok_or_else(|| io::Error::other("missing supervisor"))?
            .try_wait()?
            .map(exit_code);
        if status.is_some() {
            self.child = None;
        }
        Ok(status)
    }

    pub(crate) fn wait(&mut self) -> io::Result<i32> {
        let status = self
            .child
            .as_mut()
            .ok_or_else(|| io::Error::other("missing supervisor"))?
            .wait()
            .map(exit_code)?;
        self.child = None;
        Ok(status)
    }

    pub(crate) fn cleanup_scope(&mut self) {
        if let Some(marker) = self.scope.take() {
            let _ = kill_scope(&marker);
        }
    }

    pub(crate) fn kill_and_wait(&mut self) {
        if let Some(mut child) = self.child.take() {
            kill_and_wait_child(&mut child, true);
        }
        self.cleanup_scope();
    }

    pub(crate) fn reap_on_drop(&mut self) {
        let scope = self.scope.take();
        if let Some(mut child) = self.child.take() {
            let _ = std::thread::Builder::new()
                .name("supervisor-reaper".into())
                .spawn(move || {
                    let _ = child.wait();
                    if let Some(marker) = scope {
                        let _ = kill_scope(&marker);
                    }
                });
        } else if let Some(marker) = scope {
            let _ = kill_scope(&marker);
        }
    }
}

fn kill_and_wait_child(child: &mut Child, isolated_group: bool) {
    if let Ok(pid) = i32::try_from(child.id()) {
        for _ in 0..2 {
            signal_descendants_deepest_first(pid);
        }
        if isolated_group {
            let _ = signal_group(pid, libc::SIGKILL);
            let _ = child.kill();
            // Keep `child` unreaped while signaling the group a second time so
            // the kernel cannot recycle `pgid` before any concurrent fork dies.
            wait_for_exit_without_reaping(pid);
            let _ = signal_group(pid, libc::SIGKILL);
            let _ = child.wait();
            wait_for_group_gone(pid);
            return;
        }
    }
    let _ = child.kill();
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
        },
        control,
        stdout,
        stderr,
    })
}

pub fn create_private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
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

pub(crate) fn guard_parent(mut pipe: impl Read + Send + 'static) -> io::Result<()> {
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
            let group = unsafe { libc::getpgrp() };
            let _ = signal_group(group, libc::SIGTERM);
            std::thread::park_timeout(std::time::Duration::from_secs(2));
            let _ = signal_group(group, libc::SIGKILL);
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
    if fd.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
        loop {
            std::thread::park();
        }
    }
    // Normal Worker exit does not grant descendants permission to keep
    // writing. Wait on actual group membership, not a fixed delay in tests.
    let group = unsafe { libc::getpgrp() };
    if group_members(group).is_ok_and(|p| p.is_empty()) {
        return Ok(());
    }
    signal_group(group, libc::SIGTERM)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        if let Ok(members) = group_members(group) {
            if members.is_empty() {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                for pid in members {
                    // Recheck group membership before acting on each PID.
                    if unsafe { libc::getpgid(pid) } == group {
                        let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
                    }
                }
                for _ in 0..10 {
                    if group_members(group).is_ok_and(|p| p.is_empty()) {
                        return Ok(());
                    }
                    std::thread::park_timeout(std::time::Duration::from_millis(25));
                }
                signal_group(group, libc::SIGKILL)?;
                std::thread::park();
            }
        } else if std::time::Instant::now() >= deadline {
            signal_group(group, libc::SIGKILL)?;
            std::thread::park();
        }
        std::thread::park_timeout(std::time::Duration::from_millis(20));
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
fn procargs2_env_has_entry(buf: &[u8], target_entry: &[u8]) -> bool {
    if buf.len() < std::mem::size_of::<i32>() {
        return false;
    }
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if argc < 0 {
        return false;
    }
    let mut pos = std::mem::size_of::<i32>();
    // Skip exec_path\0
    let Some(exec_end) = buf[pos..].iter().position(|&b| b == 0) else {
        return false;
    };
    pos += exec_end + 1;
    // Skip NUL alignment padding between exec_path and argv[0]
    while pos < buf.len() && buf[pos] == 0 {
        pos += 1;
    }
    // Skip argc argument strings
    for _ in 0..argc {
        let Some(arg_end) = buf[pos..].iter().position(|&b| b == 0) else {
            return false;
        };
        pos += arg_end + 1;
    }
    // Scan NUL-terminated environment entries
    while pos < buf.len() {
        let end = buf[pos..]
            .iter()
            .position(|&b| b == 0)
            .map(|rel| pos + rel)
            .unwrap_or(buf.len());
        let entry = &buf[pos..end];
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

fn process_env_has_entry(pid: i32, target_entry: &[u8]) -> bool {
    #[cfg(target_os = "macos")]
    {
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
            return false;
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
            return false;
        }
        procargs2_env_has_entry(&buf[..actual.min(buf.len())], target_entry)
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

/// Kills every same-uid process whose environment carries `POLYCLAVE_TURN_SCOPE=<marker>`,
/// excluding the calling process and its ancestor chain, and returns how many processes were signalled.
pub fn kill_scope(marker: &str) -> usize {
    if marker.is_empty() {
        return 0;
    }
    let target = format!("{TURN_SCOPE_ENV}={marker}");
    let target_bytes = target.as_bytes();
    let procs = list_same_uid_processes();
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
}
