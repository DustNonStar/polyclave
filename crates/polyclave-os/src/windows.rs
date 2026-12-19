use super::{
    is_turn_mcp_server, normalized_exe_name, wrapper_arguments, Pipes, ProcessIdentity,
    ProcessSample, SpawnSpec, TURN_SCOPE_ENV,
};
use std::collections::{BTreeMap, HashMap};
use std::ffi::{c_void, OsStr};
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitStatus};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::*;

const FOREVER: u32 = u32::MAX;
const WAIT_SIGNALED: u32 = 0;
const KILL_WAIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const MEMBER_ACCESS: u32 = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
const STOP_MEMBER_ACCESS: u32 = MEMBER_ACCESS | PROCESS_TERMINATE;

static SCOPE_JOBS: OnceLock<Mutex<HashMap<String, Weak<OwnedHandle>>>> = OnceLock::new();

fn scope_jobs() -> &'static Mutex<HashMap<String, Weak<OwnedHandle>>> {
    SCOPE_JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) struct Process {
    child: OwnedHandle,
    job: Option<Arc<OwnedHandle>>,
    scope: Option<String>,
    pid: u32,
    cancel_deadline: Option<Instant>,
    retained: HashMap<u32, OwnedHandle>,
}

fn raw(h: &OwnedHandle) -> HANDLE {
    h.as_raw_handle()
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn ok(rc: i32) -> io::Result<()> {
    if rc == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn record_error(first: &mut Option<io::Error>, err: io::Error) {
    if first.is_none() {
        *first = Some(err);
    }
}

fn terminate_process_handle(handle: &OwnedHandle, first_err: &mut Option<io::Error>) {
    if let Err(err) = ok(unsafe { TerminateProcess(raw(handle), 125) }) {
        if err.raw_os_error() != Some(ERROR_ACCESS_DENIED as i32) {
            record_error(first_err, err);
        }
    }
}

fn remaining_timeout_ms(deadline: Instant) -> u32 {
    deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(u128::from(u32::MAX - 1)) as u32
}

fn wait_for_handle(handle: HANDLE, timeout_ms: u32) -> io::Result<()> {
    match unsafe { WaitForSingleObject(handle, timeout_ms) } {
        WAIT_SIGNALED => Ok(()),
        WAIT_TIMEOUT => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "timed out waiting for Windows process handle",
        )),
        _ => Err(io::Error::last_os_error()),
    }
}

fn query_job_active_processes(job: &OwnedHandle) -> io::Result<u32> {
    let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    ok(unsafe {
        QueryInformationJobObject(
            raw(job),
            JobObjectBasicAccountingInformation,
            (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
            size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            null_mut(),
        )
    })?;
    Ok(accounting.ActiveProcesses)
}

#[cfg(test)]
fn wait_for_zero_active_processes(
    timeout: Duration,
    query_active: impl FnMut() -> io::Result<u32>,
) -> io::Result<()> {
    super::wait_job_until(Instant::now() + timeout, [], wait_for_handle, query_active)
}

pub(crate) struct ManagedChild {
    child: Option<OwnedHandle>,
    job: Option<OwnedHandle>,
    stdin: Option<File>,
    stdout: Option<File>,
    retained: HashMap<u32, OwnedHandle>,
}

fn inheritable_stderr() -> io::Result<OwnedHandle> {
    let current = std::io::stderr().as_raw_handle();
    if !current.is_null() && current != INVALID_HANDLE_VALUE {
        let process = unsafe { GetCurrentProcess() };
        let mut dup = null_mut();
        if ok(unsafe {
            DuplicateHandle(
                process,
                current,
                process,
                &mut dup,
                0,
                1,
                DUPLICATE_SAME_ACCESS,
            )
        })
        .is_ok()
        {
            return owned(dup);
        }
    }
    let nul = File::options().write(true).open("NUL")?;
    inheritable_handle(&nul)
}

fn is_windows_batch_script(program: &OsStr) -> bool {
    Path::new(program)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

fn validate_batch_arg(arg: &OsStr) -> io::Result<()> {
    for c in arg.encode_wide() {
        if matches!(c, 0 | 0x0a | 0x0d) || c == b'%' as u16 || c == b'"' as u16 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows batch launch rejects '%', '\"', CR, LF, and NUL in paths/arguments",
            ));
        }
    }
    Ok(())
}

fn build_command_line(command: &Command) -> io::Result<Vec<u16>> {
    let mut line = Vec::new();
    let program = command.get_program();
    if is_windows_batch_script(program) {
        validate_batch_arg(program)?;
        for arg in command.get_args() {
            validate_batch_arg(arg)?;
        }
        let comspec = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
        quote(&comspec, &mut line)?;
        for flag in ["/d", "/s", "/v:off", "/c"] {
            line.push(b' ' as u16);
            line.extend(OsStr::new(flag).encode_wide());
        }
        line.push(b' ' as u16);
        line.push(b'"' as u16);
        quote(program, &mut line)?;
        for arg in command.get_args() {
            line.push(b' ' as u16);
            quote(arg, &mut line)?;
        }
        line.push(b'"' as u16);
    } else {
        quote(program, &mut line)?;
        for arg in command.get_args() {
            line.push(b' ' as u16);
            quote(arg, &mut line)?;
        }
    }
    line.push(0);
    Ok(line)
}

fn command_environment_block(command: &Command) -> io::Result<Vec<u16>> {
    let mut pairs: BTreeMap<_, _> = std::env::vars_os()
        .map(|(key, value)| (key.to_string_lossy().to_uppercase(), (key, value)))
        .collect();
    for (key, value) in command.get_envs() {
        let folded = key.to_string_lossy().to_uppercase();
        if let Some(value) = value {
            pairs.insert(folded, (key.to_owned(), value.to_owned()));
        } else {
            pairs.remove(&folded);
        }
    }
    environment_block(pairs.values().map(|(k, v)| (k.as_os_str(), v.as_os_str())))
}

fn reap_failed_launch(child: &OwnedHandle, job: &OwnedHandle) -> io::Result<()> {
    // Assignment itself might have failed. A Job close alone does not prove
    // that the suspended child is gone.
    let deadline = Instant::now() + KILL_WAIT_TIMEOUT;
    unsafe {
        TerminateProcess(raw(child), 125);
        TerminateJobObject(raw(job), 125);
    }
    super::wait_job_until(deadline, [raw(child)], wait_for_handle, || {
        query_job_active_processes(job)
    })
    .map_err(super::unconfirmed)
}

impl ManagedChild {
    pub(crate) fn spawn(command: &mut Command) -> io::Result<Self> {
        let (stdin_child, stdin_host) = pipe(true)?;
        let (stdout_host, stdout_child) = pipe(false)?;
        let stderr_child = inheritable_stderr()?;
        let handles = [raw(&stdin_child), raw(&stdout_child), raw(&stderr_child)];
        let mut attrs = Attributes::new(&handles)?;
        let mut si: STARTUPINFOEXW = unsafe { zeroed() };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [
            si.StartupInfo.hStdInput,
            si.StartupInfo.hStdOutput,
            si.StartupInfo.hStdError,
        ] = handles;
        si.lpAttributeList = attrs.ptr();

        let mut line = build_command_line(command)?;
        let env = command_environment_block(command)?;
        let cwd = command.get_current_dir().map(|dir| w(dir.as_os_str()));
        let job = kill_on_close_job()?;

        // Start suspended so no child instruction or descendant spawn can run
        // before the process is assigned to the Job Object.
        let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
        ok(unsafe {
            CreateProcessW(
                null(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
                env.as_ptr().cast(),
                cwd.as_ref().map_or(null(), |dir| dir.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            )
        })?;
        let child = owned(pi.hProcess)?;
        let thread = owned(pi.hThread)?;
        let launch = (|| {
            ok(unsafe { AssignProcessToJobObject(raw(&job), raw(&child)) })?;
            if unsafe { ResumeThread(raw(&thread)) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })();
        if let Err(err) = launch {
            reap_failed_launch(&child, &job)?;
            return Err(err);
        }
        Ok(Self {
            child: Some(child),
            job: Some(job),
            stdin: Some(File::from(stdin_host)),
            stdout: Some(File::from(stdout_host)),
            retained: HashMap::new(),
        })
    }

    pub(crate) fn spawn_in_parent_group(command: &mut Command) -> io::Result<Self> {
        Self::spawn(command)
    }

    pub(crate) fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        self.stdin
            .take()
            .map(|f| Box::new(f) as Box<dyn Write + Send>)
    }

    pub(crate) fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        self.stdout
            .take()
            .map(|f| Box::new(f) as Box<dyn Read + Send>)
    }

    pub(crate) fn kill_tree(&mut self) {
        if let Some(job) = self.job.as_ref() {
            // Retain every current member handle before the job-wide
            // termination clears its accounting, so a later kill_and_wait
            // waits on real process exits rather than on ActiveProcesses.
            let (members, _) = collect_stop_members(job, None);
            for (pid, handle) in members {
                self.retained.entry(pid).or_insert(handle);
            }
            let _ = ok(unsafe { TerminateJobObject(raw(job), 125) });
        }
        if let Some(child) = self.child.as_ref() {
            let _ = ok(unsafe { TerminateProcess(raw(child), 125) });
        }
    }

    /// Best-effort teardown used by `Drop`, so it reports rather than propagates.
    ///
    /// The waits below are bounded and every failure is reported once. Dropping
    /// the job handle in `try_kill_and_wait` keeps `KILL_ON_JOB_CLOSE` as the
    /// fail-closed guarantee: even when a snapshot, query or wait fails, closing
    /// the last job handle still terminates every process assigned to it.
    pub(crate) fn kill_and_wait(&mut self) {
        if let Err(err) = self.try_kill_and_wait() {
            // A best-effort write: `eprintln!` panics when stderr is broken, and
            // this runs from `Drop`, so a panic here could abort while unwinding.
            let _ = writeln!(
                std::io::stderr(),
                "polyclave-os: ManagedChild::kill_and_wait failed: {err}"
            );
        }
    }

    pub(crate) fn try_kill_and_wait(&mut self) -> io::Result<()> {
        self.try_kill_and_wait_with_timeout(KILL_WAIT_TIMEOUT)
    }

    fn try_kill_and_wait_with_timeout(&mut self, timeout: std::time::Duration) -> io::Result<()> {
        let deadline = Instant::now() + timeout;
        self.stdin.take();
        self.stdout.take();
        let retained = std::mem::take(&mut self.retained);
        let child = self.child.take();
        let job = self.job.take();
        let mut first_err = None;
        if let Some(job) = job {
            if let Some(child) = child.as_ref() {
                terminate_process_handle(child, &mut first_err);
            }
            if let Err(err) = drain_job_until_with(&job, child.as_ref(), retained, deadline) {
                let _ = ok(unsafe { TerminateJobObject(raw(&job), 125) });
                record_error(&mut first_err, err);
            }
        } else if let Some(child) = child.as_ref() {
            terminate_process_handle(child, &mut first_err);
            let remaining_ms = remaining_timeout_ms(deadline);
            if let Err(err) = wait_for_handle(raw(child), remaining_ms) {
                record_error(&mut first_err, err);
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

pub(crate) struct CommandTree {
    child: Option<OwnedHandle>,
    job: Option<OwnedHandle>,
}

impl CommandTree {
    pub(crate) fn spawn(command: &mut Command, stdout: File, stderr: File) -> io::Result<Self> {
        let stdin = File::open("NUL")?;
        let stdio = [stdin, stdout, stderr]
            .iter()
            .map(inheritable_handle)
            .collect::<io::Result<Vec<_>>>()?;
        let handles = [raw(&stdio[0]), raw(&stdio[1]), raw(&stdio[2])];
        let job = kill_on_close_job()?;
        let jobs = [raw(&job)];
        let mut attrs = Attributes::with_jobs(&handles, &jobs)?;
        let mut si: STARTUPINFOEXW = unsafe { zeroed() };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [
            si.StartupInfo.hStdInput,
            si.StartupInfo.hStdOutput,
            si.StartupInfo.hStdError,
        ] = handles;
        si.lpAttributeList = attrs.ptr();

        let mut line = Vec::new();
        quote(command.get_program(), &mut line)?;
        for arg in command.get_args() {
            line.push(b' ' as u16);
            quote(arg, &mut line)?;
        }
        line.push(0);
        // The broker starts with the host environment and selectively removes
        // Git overrides. Preserve those removals in the explicit Unicode block.
        let mut pairs: BTreeMap<_, _> = std::env::vars_os()
            .map(|(key, value)| (key.to_string_lossy().to_uppercase(), (key, value)))
            .collect();
        for (key, value) in command.get_envs() {
            let folded = key.to_string_lossy().to_uppercase();
            if let Some(value) = value {
                pairs.insert(folded, (key.to_owned(), value.to_owned()));
            } else {
                pairs.remove(&folded);
            }
        }
        let env = environment_block(pairs.values().map(|(k, v)| (k.as_os_str(), v.as_os_str())))?;
        let cwd = command.get_current_dir().map(|dir| w(dir.as_os_str()));
        let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
        ok(unsafe {
            CreateProcessW(
                w(command.get_program()).as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
                env.as_ptr().cast(),
                cwd.as_ref().map_or(null(), |dir| dir.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            )
        })?;
        let child = owned(pi.hProcess)?;
        drop(owned(pi.hThread)?);
        Ok(Self {
            child: Some(child),
            job: Some(job),
        })
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let child = self.child.as_ref().expect("running command");
        match unsafe { WaitForSingleObject(raw(child), 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_SIGNALED => {
                let mut code = 0;
                if let Err(err) = ok(unsafe { GetExitCodeProcess(raw(child), &mut code) }) {
                    self.drain()?;
                    return Err(err);
                }
                self.drain()?;
                Ok(Some(ExitStatus::from_raw(code)))
            }
            _ => {
                let err = io::Error::last_os_error();
                self.drain()?;
                Err(err)
            }
        }
    }

    pub(crate) fn drain(&mut self) -> io::Result<()> {
        let Some(job) = self.job.take() else {
            return Ok(());
        };
        let child = self.child.take().expect("command owns a process handle");
        let deadline = Instant::now() + KILL_WAIT_TIMEOUT;
        if let Err(err) = drain_job_until(&job, &child, deadline) {
            // Closing the Job requests termination via KILL_ON_JOB_CLOSE;
            // propagate StopUnconfirmed so callers durably quarantine the workspace.
            let _ = unsafe { TerminateJobObject(raw(&job), 125) };
            drop(job);
            return Err(super::unconfirmed(err));
        }
        Ok(())
    }
}

impl Drop for CommandTree {
    fn drop(&mut self) {
        if let Err(err) = self.drain() {
            let _ = writeln!(std::io::stderr(), "polyclave-os: {err}");
        }
    }
}

fn drain_job_until_with(
    job: &OwnedHandle,
    child: Option<&OwnedHandle>,
    mut members: HashMap<u32, OwnedHandle>,
    deadline: Instant,
) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let mut first_err = None;
    loop {
        let pids = job_process_ids(job, Some(deadline))?;
        for pid in &pids {
            if members.contains_key(pid) {
                continue;
            }
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match resolve_job_member_with_access(job, *pid, STOP_MEMBER_ACCESS) {
                Ok(Some(handle)) => {
                    terminate_process_handle(&handle, &mut first_err);
                    members.insert(*pid, handle);
                }
                Ok(None) => {}
                Err(err) => record_error(&mut first_err, err),
            }
        }
        if let Some(err) = first_err.take() {
            return Err(err);
        }
        if pids.is_empty() {
            break;
        }
        // Wait for every retained process handle to signal before rescanning
        // the job; a descendant created while its parent was terminating shows
        // up in the next snapshot.
        for handle in members.values() {
            wait_for_handle(raw(handle), remaining_timeout_ms(deadline))?;
        }
    }
    // Keep a fail-closed safety net for a process that raced association
    // during the last scan. Completion is proven by the retained process
    // handles, never by ActiveProcesses alone: after TerminateJobObject the
    // job can report zero active processes while handles are unsignaled.
    ok(unsafe { TerminateJobObject(raw(job), 125) })?;
    let mut handles: Vec<HANDLE> = members.values().map(raw).collect();
    if let Some(child) = child {
        handles.push(raw(child));
    }
    super::wait_job_until(deadline, handles, wait_for_handle, || {
        query_job_active_processes(job)
    })
}

fn drain_job_until(job: &OwnedHandle, child: &OwnedHandle, deadline: Instant) -> io::Result<()> {
    drain_job_until_with(job, Some(child), HashMap::new(), deadline)
}

fn inheritable_handle(file: &File) -> io::Result<OwnedHandle> {
    let process = unsafe { GetCurrentProcess() };
    let mut handle = null_mut();
    ok(unsafe {
        DuplicateHandle(
            process,
            file.as_raw_handle(),
            process,
            &mut handle,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    })?;
    owned(handle)
}

fn resolve_job_member_with_access(
    job: &OwnedHandle,
    pid: u32,
    access: u32,
) -> io::Result<Option<OwnedHandle>> {
    let handle = owned(unsafe { OpenProcess(access, 0, pid) });
    match handle {
        Ok(handle) => {
            let mut member = 0;
            ok(unsafe { IsProcessInJob(raw(&handle), raw(job), &mut member) })?;
            Ok((member != 0).then_some(handle))
        }
        Err(error) if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => Ok(None),
        Err(error) => Err(error),
    }
}

fn resolve_job_member(job: &OwnedHandle, pid: u32) -> io::Result<Option<OwnedHandle>> {
    resolve_job_member_with_access(job, pid, MEMBER_ACCESS)
}

fn collect_job_member_handles<F>(
    pids: &[usize],
    mut resolve_member: F,
) -> (Vec<OwnedHandle>, Option<io::Error>)
where
    F: FnMut(u32) -> io::Result<Option<OwnedHandle>>,
{
    let mut handles = Vec::new();
    let mut first_err = None;
    for &pid in pids {
        match resolve_member(pid as u32) {
            Ok(Some(handle)) => handles.push(handle),
            Ok(None) => {}
            Err(err) => record_error(&mut first_err, err),
        }
    }
    (handles, first_err)
}

fn job_members_best_effort(job: &OwnedHandle) -> (Vec<OwnedHandle>, Option<io::Error>) {
    job_members_before(job, None)
}

fn job_process_ids(job: &OwnedHandle, deadline: Option<Instant>) -> io::Result<Vec<u32>> {
    const HEADER: usize = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
    let mut buffer = vec![0usize; 16];
    loop {
        if deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let queried = ok(unsafe {
            QueryInformationJobObject(
                raw(job),
                JobObjectBasicProcessIdList,
                buffer.as_mut_ptr().cast(),
                std::mem::size_of_val(buffer.as_slice()) as u32,
                null_mut(),
            )
        });
        match queried {
            Err(error) if error.raw_os_error() == Some(ERROR_MORE_DATA as i32) => {
                buffer.resize(buffer.len() * 2, 0);
                continue;
            }
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
        if list.NumberOfAssignedProcesses > list.NumberOfProcessIdsInList {
            buffer.resize(buffer.len() * 2, 0);
            continue;
        }
        let start = HEADER / size_of::<usize>();
        let pids = &buffer[start..start + list.NumberOfProcessIdsInList as usize];
        return Ok(pids.iter().map(|&pid| pid as u32).collect());
    }
}

fn collect_stop_members(
    job: &OwnedHandle,
    deadline: Option<Instant>,
) -> (HashMap<u32, OwnedHandle>, Option<io::Error>) {
    let pids = match job_process_ids(job, deadline) {
        Ok(pids) => pids,
        Err(err) => return (HashMap::new(), Some(err)),
    };
    let mut members = HashMap::new();
    let mut first_err = None;
    for pid in pids {
        if deadline.is_some_and(|end| Instant::now() >= end) {
            record_error(&mut first_err, io::ErrorKind::TimedOut.into());
            break;
        }
        match resolve_job_member_with_access(job, pid, STOP_MEMBER_ACCESS) {
            Ok(Some(handle)) => {
                members.insert(pid, handle);
            }
            Ok(None) => {}
            Err(err) => record_error(&mut first_err, err),
        }
    }
    (members, first_err)
}

fn job_members_before(
    job: &OwnedHandle,
    deadline: Option<Instant>,
) -> (Vec<OwnedHandle>, Option<io::Error>) {
    let pids = match job_process_ids(job, deadline) {
        Ok(pids) => pids,
        Err(err) => return (Vec::new(), Some(err)),
    };
    let pids: Vec<usize> = pids.into_iter().map(|pid| pid as usize).collect();
    collect_job_member_handles(&pids, |pid| {
        if deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        resolve_job_member(job, pid)
    })
}

impl Process {
    pub(crate) fn pid(&self) -> u32 {
        self.pid
    }

    fn clear_scope_registration(&mut self) {
        if let Some(marker) = self.scope.take() {
            let mut map = scope_jobs().lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&marker);
        }
    }

    pub(crate) fn cancel(&mut self) -> io::Result<()> {
        self.clear_scope_registration();
        let deadline = *self
            .cancel_deadline
            .get_or_insert_with(|| Instant::now() + KILL_WAIT_TIMEOUT);
        let Some(job) = self.job.as_ref() else {
            return Ok(());
        };
        // Capture every current member's process handle before terminating.
        // After TerminateJobObject a job can report no active processes while
        // the process handles are still unsignaled, so retained handles are
        // the only positive stop evidence for wait()/kill_and_wait().
        let (members, mut first_err) = collect_stop_members(job, Some(deadline));
        for (pid, handle) in members {
            self.retained.entry(pid).or_insert(handle);
        }
        for handle in self.retained.values() {
            terminate_process_handle(handle, &mut first_err);
        }
        terminate_process_handle(&self.child, &mut first_err);
        if first_err.is_some() {
            // The retained set may be incomplete; fall back to the job-wide
            // kill but report the stop as unconfirmed.
            let _ = ok(unsafe { TerminateJobObject(raw(job), 125) });
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<i32>> {
        match unsafe { WaitForSingleObject(raw(&self.child), 0) } {
            WAIT_SIGNALED => self.wait().map(Some),
            WAIT_TIMEOUT
                if self
                    .cancel_deadline
                    .is_some_and(|deadline| Instant::now() >= deadline) =>
            {
                Err(io::ErrorKind::TimedOut.into())
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub(crate) fn wait(&mut self) -> io::Result<i32> {
        let timeout = self.cancel_deadline.map_or(FOREVER, |deadline| {
            deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(u128::from(u32::MAX - 1)) as u32
        });
        wait_for_handle(raw(&self.child), timeout)?;
        let mut code = 0;
        ok(unsafe { GetExitCodeProcess(raw(&self.child), &mut code) })?;
        self.kill_and_wait()?;
        let exit = if code >= 0x8000_0000 {
            (code & 0x7fff_ffff).max(1) as i32
        } else {
            code as i32
        };
        Ok(exit)
    }

    pub(crate) fn kill_and_wait(&mut self) -> io::Result<()> {
        self.clear_scope_registration();
        let job = self
            .job
            .take()
            .ok_or_else(|| io::Error::other("missing supervisor job"))?;
        let deadline = self
            .cancel_deadline
            .unwrap_or_else(|| Instant::now() + KILL_WAIT_TIMEOUT);
        let retained = std::mem::take(&mut self.retained);
        let result = drain_job_until_with(&job, Some(&self.child), retained, deadline);
        if result.is_err() {
            // A failed snapshot can precede the drain's termination request.
            // Preserve kill-on-close and explicitly terminate even if a sampler
            // briefly holds another Arc to this Job.
            let _ = unsafe { TerminateJobObject(raw(&job), 125) };
        }
        result
    }

    pub(crate) fn cleanup_scope(&mut self) {
        self.clear_scope_registration();
    }
}

fn w(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

fn quote(arg: &OsStr, out: &mut Vec<u16>) -> io::Result<()> {
    let mut slashes = 0;
    out.push(b'"' as u16);
    for c in arg.encode_wide() {
        if c == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "embedded NUL argument",
            ));
        }
        if c == b'\\' as u16 {
            slashes += 1;
            continue;
        }
        out.extend(std::iter::repeat_n(
            b'\\' as u16,
            if c == b'"' as u16 {
                2 * slashes + 1
            } else {
                slashes
            },
        ));
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
    out.push(b'"' as u16);
    Ok(())
}

fn pipe(child_reads: bool) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut sa: SECURITY_ATTRIBUTES = unsafe { zeroed() };
    sa.nLength = size_of::<SECURITY_ATTRIBUTES>() as u32;
    sa.bInheritHandle = 1;
    let (mut rd, mut wr) = (null_mut(), null_mut());
    ok(unsafe { CreatePipe(&mut rd, &mut wr, &sa, 0) })?;
    let (rd, wr) = (owned(rd)?, owned(wr)?);
    let parent = if child_reads { &wr } else { &rd };
    ok(unsafe { SetHandleInformation(raw(parent), HANDLE_FLAG_INHERIT, 0) })?;
    Ok((rd, wr))
}

struct Attributes {
    mem: Vec<usize>,
}
impl Attributes {
    fn new(handles: &[HANDLE]) -> io::Result<Self> {
        Self::with_jobs(handles, &[])
    }

    fn with_jobs(handles: &[HANDLE], jobs: &[HANDLE]) -> io::Result<Self> {
        let count = if jobs.is_empty() { 1 } else { 2 };
        let mut bytes = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes) };
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut mem = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = mem.as_mut_ptr().cast();
        ok(unsafe { InitializeProcThreadAttributeList(list, count, 0, &mut bytes) })?;
        let mut result = Self { mem };
        result.set_handles(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles)?;
        if !jobs.is_empty() {
            result.set_handles(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs)?;
        }
        Ok(result)
    }

    fn set_handles(&mut self, attribute: u32, handles: &[HANDLE]) -> io::Result<()> {
        ok(unsafe {
            UpdateProcThreadAttribute(
                self.ptr(),
                0,
                attribute as usize,
                handles.as_ptr().cast(),
                std::mem::size_of_val(handles),
                null_mut(),
                null(),
            )
        })
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.mem.as_mut_ptr().cast()
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.ptr());
        }
    }
}

pub(crate) fn spawn(spec: &SpawnSpec) -> io::Result<Pipes> {
    let (input_child, input_host) = pipe(true)?;
    let (output_host, output_child) = pipe(false)?;
    let (error_host, error_child) = pipe(false)?;
    let handles = [raw(&input_child), raw(&output_child), raw(&error_child)];
    let mut attrs = Attributes::new(&handles)?;
    let mut si: STARTUPINFOEXW = unsafe { zeroed() };
    si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    [
        si.StartupInfo.hStdInput,
        si.StartupInfo.hStdOutput,
        si.StartupInfo.hStdError,
    ] = handles;
    si.lpAttributeList = attrs.ptr();
    let mut line = Vec::new();
    quote(spec.supervisor.as_os_str(), &mut line)?;
    for arg in wrapper_arguments(spec) {
        line.push(b' ' as u16);
        quote(&arg, &mut line)?;
    }
    line.push(0);
    let mut pairs = spec.env.clone();
    pairs.sort_by_key(|(key, _)| key.to_string_lossy().to_uppercase());
    let env = environment_block(pairs.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str())))?;

    let scope = spec
        .env
        .iter()
        .rev()
        .find(|(k, _)| k == TURN_SCOPE_ENV)
        .and_then(|(_, v)| v.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let job = Arc::new(kill_on_close_job()?);
    let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
    ok(unsafe {
        CreateProcessW(
            w(spec.supervisor.as_os_str()).as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            env.as_ptr().cast(),
            w(spec.cwd.as_os_str()).as_ptr(),
            &si.StartupInfo,
            &mut pi,
        )
    })?;
    let child = owned(pi.hProcess)?;
    let thread = owned(pi.hThread)?;
    let launch = (|| {
        ok(unsafe { AssignProcessToJobObject(raw(&job), raw(&child)) })?;
        if unsafe { ResumeThread(raw(&thread)) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();
    if let Err(error) = launch {
        reap_failed_launch(&child, &job)?;
        return Err(error);
    }
    if let Some(marker) = scope.as_ref() {
        let mut map = scope_jobs().lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, weak| weak.strong_count() > 0);
        map.insert(marker.clone(), Arc::downgrade(&job));
    }
    Ok(Pipes {
        process: Process {
            child,
            job: Some(job),
            scope,
            pid: pi.dwProcessId,
            cancel_deadline: None,
            retained: HashMap::new(),
        },
        control: Box::new(File::from(input_host)),
        stdout: Box::new(File::from(output_host)),
        stderr: Box::new(File::from(error_host)),
    })
}

fn environment_block<'a>(
    pairs: impl IntoIterator<Item = (&'a OsStr, &'a OsStr)>,
) -> io::Result<Vec<u16>> {
    let mut env = Vec::<u16>::new();
    for (key, value) in pairs {
        if key.is_empty()
            || key.encode_wide().any(|c| c == 0 || c == b'=' as u16)
            || value.encode_wide().any(|c| c == 0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid environment entry",
            ));
        }
        env.extend(key.encode_wide());
        env.push(b'=' as u16);
        env.extend(value.encode_wide());
        env.push(0);
    }
    if env.is_empty() {
        env.push(0);
    }
    env.push(0);

    Ok(env)
}

fn kill_on_close_job() -> io::Result<OwnedHandle> {
    let job = owned(unsafe { CreateJobObjectW(null(), null()) })?;
    let mut options: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    options.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    ok(unsafe {
        SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&options as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    })?;
    Ok(job)
}

pub(crate) fn guard_parent(_pipe: impl io::Read + Send + 'static) -> io::Result<()> {
    // Parent-owned non-inherited Job handle is the writer exclusion guarantee.
    Ok(())
}
pub(crate) fn finish_parent_guard() -> io::Result<()> {
    Ok(())
}

pub(crate) fn sync_marker_parent(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn process_image_name(handle: &OwnedHandle) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let rc = unsafe { QueryFullProcessImageNameW(raw(handle), 0, buf.as_mut_ptr(), &mut len) };
    if rc == 0 || len == 0 {
        return None;
    }
    String::from_utf16(&buf[..len as usize]).ok()
}

/// Returns live processes belonging to the turn identified by `marker`,
/// excluding the caller, the turn's own `root_pid` (if provided), and the
/// turn's own long-lived MCP server children.
///
/// The environment on Windows is not readable for other processes without
/// reading remote PEB memory, so on Windows the signal comes from the turn's
/// Job Object process list (`JobObjectBasicProcessIdList`) plus
/// `GetProcessTimes` instead of scanning process environments.
/// `QueryFullProcessImageNameW` provides the executable path as `command_line`
/// (per-process argv is not exposed here). Because argv is unavailable, job
/// members whose image name starts with `polyclaved` are excluded as the
/// turn's `polyclaved mcp-lead` MCP child, alongside dedicated MCP binaries
/// matched by `is_turn_mcp_server`; runner-invoked MCP servers (e.g. `node` or
/// `python`) are only matched by argv on Unix. Processes that cannot be
/// inspected are skipped, and an unknown marker returns an empty list.
/// Returns every live member of the turn's job object without asking for a marker.
///
/// A helper that was just created can be missing from a marker-based read; the baseline
/// is taken from the job's member list instead, so a process that exists is a process
/// that is in the baseline.
pub fn scope_subtree(root_pid: u32) -> Vec<ProcessSample> {
    let job = {
        let mut map = scope_jobs().lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, weak| weak.strong_count() > 0);
        map.values().find_map(Weak::upgrade)
    };
    let Some(job) = job else {
        return Vec::new();
    };
    let self_pid = unsafe { GetCurrentProcessId() };
    let (handles, _) = job_members_best_effort(&job);
    let mut samples = Vec::new();
    for handle in handles {
        let pid = unsafe { GetProcessId(raw(&handle)) };
        if pid == 0 || pid == self_pid || pid == root_pid {
            continue;
        }
        if unsafe { WaitForSingleObject(raw(&handle), 0) } == WAIT_SIGNALED {
            continue;
        }
        let (mut created, mut exited, mut kernel, mut user): (
            FILETIME,
            FILETIME,
            FILETIME,
            FILETIME,
        ) = unsafe { zeroed() };
        if ok(unsafe {
            GetProcessTimes(
                raw(&handle),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        })
        .is_err()
        {
            continue;
        }
        let ticks =
            u128::from(filetime_to_u64(kernel)).saturating_add(u128::from(filetime_to_u64(user)));
        let cpu_time =
            Duration::from_nanos(ticks.saturating_mul(100).min(u128::from(u64::MAX)) as u64);
        samples.push(ProcessSample {
            pid,
            ppid: process_parent_pid(&handle),
            command_line: process_image_name(&handle).into_iter().collect(),
            cpu_time,
        });
    }
    samples
}

pub fn scope_children(marker: &str, root_pid: Option<u32>) -> Vec<ProcessSample> {
    if marker.is_empty() {
        return Vec::new();
    }
    let job = {
        let mut map = scope_jobs().lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, weak| weak.strong_count() > 0);
        map.get(marker).and_then(Weak::upgrade)
    };
    let Some(job) = job else {
        return Vec::new();
    };
    let self_pid = unsafe { GetCurrentProcessId() };
    let (handles, _) = job_members_best_effort(&job);
    let mut samples = Vec::new();
    for handle in handles {
        let pid = unsafe { GetProcessId(raw(&handle)) };
        if pid == 0 || pid == self_pid || root_pid == Some(pid) {
            continue;
        }
        if unsafe { WaitForSingleObject(raw(&handle), 0) } == WAIT_SIGNALED {
            continue;
        }
        let (mut created, mut exited, mut kernel, mut user): (
            FILETIME,
            FILETIME,
            FILETIME,
            FILETIME,
        ) = unsafe { zeroed() };
        if ok(unsafe {
            GetProcessTimes(
                raw(&handle),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        })
        .is_err()
        {
            continue;
        }
        let ticks =
            u128::from(filetime_to_u64(kernel)).saturating_add(u128::from(filetime_to_u64(user)));
        let nanos = ticks.saturating_mul(100);
        let cpu_time = Duration::from_nanos(nanos.min(u128::from(u64::MAX)) as u64);
        let command_line = process_image_name(&handle).into_iter().collect::<Vec<_>>();
        if is_windows_turn_mcp_image(&command_line) {
            continue;
        }
        samples.push(ProcessSample {
            pid,
            ppid: process_parent_pid(&handle),
            command_line,
            cpu_time,
        });
    }
    samples
}

#[repr(C)]
struct ProcessBasicInformation {
    reserved1: *mut c_void,
    peb_base_address: *mut c_void,
    reserved2: [*mut c_void; 2],
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
}

fn process_parent_pid(handle: &OwnedHandle) -> u32 {
    let mut info: ProcessBasicInformation = unsafe { zeroed() };
    let status = unsafe {
        NtQueryInformationProcess(
            raw(handle),
            0,
            (&mut info as *mut ProcessBasicInformation).cast(),
            size_of::<ProcessBasicInformation>() as u32,
            null_mut(),
        )
    };
    if status >= 0 {
        u32::try_from(info.inherited_from_unique_process_id).unwrap_or(0)
    } else {
        0
    }
}

fn is_windows_turn_mcp_image(command_line: &[String]) -> bool {
    is_turn_mcp_server(command_line)
        || command_line
            .first()
            .is_some_and(|image| normalized_exe_name(image).starts_with("polyclaved"))
}

pub fn process_identity(pid: u32) -> io::Result<Option<ProcessIdentity>> {
    let handle = match owned(unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid)
    }) {
        Ok(handle) => handle,
        Err(e)
            if matches!(
                e.raw_os_error(),
                Some(x) if x == ERROR_INVALID_PARAMETER as i32 || x == ERROR_ACCESS_DENIED as i32
            ) =>
        {
            return Ok(None)
        }
        Err(e) => return Err(e),
    };
    if unsafe { WaitForSingleObject(raw(&handle), 0) } == WAIT_SIGNALED {
        return Ok(None);
    }
    let (mut created, mut exited, mut kernel, mut user): (FILETIME, FILETIME, FILETIME, FILETIME) =
        unsafe { zeroed() };
    ok(unsafe {
        GetProcessTimes(
            raw(&handle),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    })?;
    let time = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Ok(Some(ProcessIdentity {
        pid,
        started_at: time.to_string(),
    }))
}

/// Monotonic start-time sort key for `pid` (100ns FILETIME ticks on Windows).
pub fn process_start_key(pid: u32) -> Option<u64> {
    process_identity(pid)
        .ok()
        .flatten()?
        .started_at
        .parse::<u64>()
        .ok()
}

/// Host-visible network socket inspection is currently Unix-only: without
/// additional Win32 IP Helper features (`GetExtendedTcpTable`/`GetExtendedUdpTable`),
/// Windows returns `false` here (Polyclave lock inspection and Job-safe
/// single-process termination still apply on Windows).
pub fn has_active_network_connection(_pid: u32) -> bool {
    false
}

/// Stops ONLY the single process identified by `identity` without terminating
/// the turn's Job Object, so the supervisor, CLI, and ACP bridge remain untouched.
///
/// Verifies creation time (and Job Object membership when `scope_marker` is
/// supplied) before calling `TerminateProcess`.
pub fn stop_single_process(
    identity: &ProcessIdentity,
    scope_marker: Option<&str>,
) -> io::Result<bool> {
    let self_pid = unsafe { GetCurrentProcessId() };
    if identity.pid == 0 || identity.pid == self_pid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to terminate pid 0 or self",
        ));
    }
    let handle = match owned(unsafe { OpenProcess(STOP_MEMBER_ACCESS, 0, identity.pid) }) {
        Ok(handle) => handle,
        Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => return Ok(false),
        Err(e) => return Err(e),
    };
    if unsafe { WaitForSingleObject(raw(&handle), 0) } == WAIT_SIGNALED {
        return Ok(false);
    }
    let (mut created, mut exited, mut kernel, mut user): (FILETIME, FILETIME, FILETIME, FILETIME) =
        unsafe { zeroed() };
    ok(unsafe {
        GetProcessTimes(
            raw(&handle),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    })?;
    let started_at = filetime_to_u64(created).to_string();
    if started_at != identity.started_at {
        return Ok(false);
    }
    if let Some(marker) = scope_marker.filter(|m| !m.is_empty()) {
        let job = {
            let map = scope_jobs().lock().unwrap_or_else(|e| e.into_inner());
            map.get(marker).and_then(Weak::upgrade)
        };
        if let Some(job) = job {
            let mut member = 0;
            ok(unsafe { IsProcessInJob(raw(&handle), raw(&job), &mut member) })?;
            if member == 0 {
                return Ok(false);
            }
        }
    }
    if let Err(err) = ok(unsafe { TerminateProcess(raw(&handle), 125) }) {
        if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32)
            && unsafe { WaitForSingleObject(raw(&handle), 0) } == WAIT_SIGNALED
        {
            return Ok(false);
        }
        return Err(err);
    }
    let _ = wait_for_handle(raw(&handle), 1000);
    Ok(true)
}

pub(crate) fn kill_process_tree(id: &ProcessIdentity) -> io::Result<()> {
    // The host owns the only Job handle: after it dies, the kernel terminates the job.
    // A still-matching process is not proof that its job has quiesced.
    if process_identity(id.pid)?.as_ref() == Some(id) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "old supervisor still running",
        ));
    }
    Ok(())
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, data: *mut c_void, len: u32, used: *mut u32) -> i32;
    fn NtQueryInformationProcess(
        handle: HANDLE,
        class: u32,
        data: *mut c_void,
        len: u32,
        used: *mut u32,
    ) -> i32;
}

#[repr(C)]
struct BootEnvironment {
    guid: [u8; 16],
    firmware: u32,
    flags: u64,
}

#[repr(C)]
struct TimeOfDay {
    boot: i64,
    current: i64,
    zone_bias: i64,
    zone_id: u32,
    reserved: u32,
    boot_bias: u64,
    sleep_bias: u64,
}

pub fn boot_epoch() -> io::Result<String> {
    let mut data: BootEnvironment = unsafe { zeroed() };
    let code = unsafe {
        NtQuerySystemInformation(
            90,
            (&mut data as *mut BootEnvironment).cast(),
            size_of::<BootEnvironment>() as u32,
            null_mut(),
        )
    };
    if code >= 0 && data.guid != [0; 16] {
        let mut hex = String::with_capacity(32);
        use std::fmt::Write as _;
        for b in data.guid {
            let _ = write!(hex, "{b:02x}");
        }
        return Ok(hex);
    }
    let mut time: TimeOfDay = unsafe { zeroed() };
    let code = unsafe {
        NtQuerySystemInformation(
            3,
            (&mut time as *mut TimeOfDay).cast(),
            size_of::<TimeOfDay>() as u32,
            null_mut(),
        )
    };
    if code < 0 {
        return Err(io::Error::other("Windows boot identifier unavailable"));
    }
    let bias = i64::try_from(time.boot_bias).map_err(io::Error::other)?;
    time.boot
        .checked_sub(bias)
        .map(|v| format!("time:{v}"))
        .ok_or_else(|| io::Error::other("invalid Windows boot bias"))
}

struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

#[path = "windows/private_files.rs"]
pub(crate) mod private_files;

fn token_info(class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<usize>> {
    let mut token = null_mut();
    ok(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
    let token = owned(token)?;
    let mut len = 0;
    unsafe {
        GetTokenInformation(raw(&token), class, null_mut(), 0, &mut len);
    }
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
    let result =
        unsafe { GetTokenInformation(raw(&token), class, buf.as_mut_ptr().cast(), len, &mut len) };
    ok(result)?;
    Ok(buf)
}

fn sid_string(sid: *mut c_void) -> io::Result<String> {
    let mut string = null_mut();
    ok(unsafe { ConvertSidToStringSidW(sid, &mut string) })?;
    let allocated = Local(string.cast());
    let n = (0..)
        .take_while(|&i| unsafe { *string.add(i) != 0 })
        .count();
    let result = String::from_utf16(unsafe { std::slice::from_raw_parts(string, n) })
        .map_err(io::Error::other)?;
    drop(allocated);
    Ok(result)
}

fn current_user_sid() -> io::Result<String> {
    let buf = token_info(TokenUser)?;
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
    sid_string(user.User.Sid)
}

fn default_owner_sid() -> io::Result<String> {
    let buf = token_info(TokenOwner)?;
    let owner = unsafe { &*buf.as_ptr().cast::<TOKEN_OWNER>() };
    sid_string(owner.Owner)
}

fn only_current_user() -> io::Result<Local> {
    let sid = current_user_sid()?;
    let mut sd = null_mut();
    ok(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w(OsStr::new(&format!("D:P(A;;FA;;;{sid})"))).as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    })?;
    Ok(Local(sd))
}

fn security_attributes(sd: &Local) -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: 0,
    }
}

pub fn create_private_dir(path: &Path) -> io::Result<()> {
    let sd = only_current_user()?;
    ok(unsafe { CreateDirectoryW(w(path.as_os_str()).as_ptr(), &security_attributes(&sd)) })
}

/// Always true on Windows because the temp directory is per-user; ownership is checked only on Unix.
pub fn is_owned_by_current_user(_metadata: &std::fs::Metadata) -> bool {
    true
}

pub fn write_private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let sd = only_current_user()?;
    let file = owned(unsafe {
        CreateFileW(
            w(path.as_os_str()).as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &security_attributes(&sd),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    })?;
    let mut file = File::from(file);
    file.write_all(contents)?;
    file.sync_all()
}

pub(crate) fn prepare_isolated_link(source: &Path, destination: &Path) -> io::Result<()> {
    if source.is_dir() {
        return junction::create(source, destination);
    }
    let mut f = File::open(source)?;
    let mut data = Vec::new();
    use std::io::Read as _;
    f.read_to_end(&mut data)?;
    write_private_file(destination, &data)
}

pub fn desktop_idle_secs() -> Option<u32> {
    #[repr(C)]
    struct LastInputInfo {
        cb_size: u32,
        dw_time: u32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }
    let mut info = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        dw_time: 0,
    };
    let ok = unsafe { GetLastInputInfo(&mut info) };
    if ok == 0 {
        return None;
    }
    let tick = unsafe { GetTickCount() };
    Some(tick.wrapping_sub(info.dw_time) / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::process::CommandExt;

    fn decode_wide_command_line(wide: &[u16]) -> String {
        assert_eq!(
            wide.last().copied(),
            Some(0),
            "command line must be NUL-terminated"
        );
        String::from_utf16(&wide[..wide.len() - 1]).expect("valid UTF-16 command line")
    }

    fn batch_command_tail(command: &Command) -> (OsString, String) {
        let comspec = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
        let mut quoted_comspec = Vec::new();
        quote(&comspec, &mut quoted_comspec).unwrap();
        let quoted_comspec = String::from_utf16(&quoted_comspec).unwrap();
        let full = decode_wide_command_line(&build_command_line(command).unwrap());
        let prefix = format!("{quoted_comspec} ");
        let tail = full
            .strip_prefix(&prefix)
            .expect("batch command line should start with quoted COMSPEC");
        (comspec, tail.to_owned())
    }

    #[test]
    fn build_command_line_disables_delayed_expansion_for_batch_scripts() {
        let mut cmd = Command::new(r"C:\tmp\bang!dir\!TEMP!\echo.cmd");
        cmd.arg("!TEMP!").arg("unmatched!arg");
        let (_, tail) = batch_command_tail(&cmd);
        assert_eq!(
            tail,
            r#"/d /s /v:off /c ""C:\tmp\bang!dir\!TEMP!\echo.cmd" "!TEMP!" "unmatched!arg"""#
        );

        let mut bat_cmd = Command::new(r"C:\tmp\bang!dir\run.BAT");
        bat_cmd.arg("unmatched!arg");
        let (_, bat_tail) = batch_command_tail(&bat_cmd);
        assert_eq!(
            bat_tail,
            r#"/d /s /v:off /c ""C:\tmp\bang!dir\run.BAT" "unmatched!arg"""#
        );

        let mut exe_cmd = Command::new(r"C:\tmp\tool.exe");
        exe_cmd.arg("%TEMP%").arg(r#"a"b"#);
        let exe_line = decode_wide_command_line(&build_command_line(&exe_cmd).unwrap());
        assert!(!exe_line.contains("/v:off"));
    }

    #[test]
    fn validate_batch_arg_rejects_quotes_percent_and_control_chars() {
        for ok_arg in [
            r"C:\tmp\bang!dir\!TEMP!\echo.cmd",
            "!TEMP!",
            "unmatched!arg",
            "with spaces",
        ] {
            validate_batch_arg(OsStr::new(ok_arg)).unwrap();
        }

        for bad_arg in [
            r#"C:\bad"dir\run.cmd"#,
            r#"arg"with"quotes"#,
            r"C:\Work\%TEMP%\isolated",
            "line1\nline2",
            "line1\rline2",
            "nul\0byte",
        ] {
            let err = validate_batch_arg(OsStr::new(bad_arg))
                .err()
                .unwrap_or_else(|| panic!("expected InvalidInput for {bad_arg:?}"));
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }

        let bad_cmd_prog = Command::new(r#"C:\bad"dir\run.cmd"#);
        assert_eq!(
            build_command_line(&bad_cmd_prog).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );

        let bad_bat_prog = Command::new(r#"C:\bad"dir\run.bat"#);
        assert_eq!(
            build_command_line(&bad_bat_prog).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );

        let mut bad_batch_arg = Command::new(r"C:\tmp\run.cmd");
        bad_batch_arg.arg(r#"bad"arg"#);
        assert_eq!(
            build_command_line(&bad_batch_arg).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn batch_command_line_v_off_overrides_enabled_delayed_expansion() {
        let dir = tempfile::tempdir().unwrap();
        let plain_script = dir.path().join("plain.cmd");
        std::fs::write(
            &plain_script,
            "@echo off\r\necho ARG1=%~1\r\necho ARG2=%~2\r\n",
        )
        .unwrap();

        let mut plain_cmd = Command::new(&plain_script);
        plain_cmd.arg("!POLYCLAVE_BANG_PROBE!").arg("unmatched!arg");
        let (comspec, plain_tail) = batch_command_tail(&plain_cmd);
        let without_v_off = plain_tail.replacen("/v:off ", "", 1);
        assert_ne!(without_v_off, plain_tail);

        let expanded_out = Command::new(&comspec)
            .arg("/v:on")
            .raw_arg(&without_v_off)
            .env("POLYCLAVE_BANG_PROBE", "EXPANDED")
            .output()
            .unwrap();
        assert!(expanded_out.status.success());
        let expanded_stdout = String::from_utf8(expanded_out.stdout).unwrap();
        assert_eq!(
            expanded_stdout.lines().collect::<Vec<_>>(),
            vec!["ARG1=EXPANDED", "ARG2=unmatchedarg"]
        );

        let protected_out = Command::new(&comspec)
            .arg("/v:on")
            .raw_arg(&plain_tail)
            .env("POLYCLAVE_BANG_PROBE", "EXPANDED")
            .output()
            .unwrap();
        assert!(protected_out.status.success());
        let protected_stdout = String::from_utf8(protected_out.stdout).unwrap();
        assert_eq!(
            protected_stdout.lines().collect::<Vec<_>>(),
            vec!["ARG1=!POLYCLAVE_BANG_PROBE!", "ARG2=unmatched!arg"]
        );

        let bang_dir = dir.path().join("bang!dir").join("!TEMP!");
        std::fs::create_dir_all(&bang_dir).unwrap();
        let bang_script = bang_dir.join("echo.cmd");
        std::fs::write(
            &bang_script,
            "@echo off\r\nset LOCAL_PROBE=EXPANDED\r\necho SCRIPT=%~0\r\necho ARG1=%~1\r\necho ARG2=%~2\r\necho ARG3=%~3\r\necho LITERAL=!LOCAL_PROBE!\r\n",
        )
        .unwrap();

        let mut bang_cmd = Command::new(&bang_script);
        bang_cmd
            .arg("!TEMP!")
            .arg("unmatched!arg")
            .arg(r"dir\!POLYCLAVE_BANG_PROBE!\bang!dir");
        let (comspec, bang_tail) = batch_command_tail(&bang_cmd);
        let bang_out = Command::new(&comspec)
            .arg("/v:on")
            .raw_arg(&bang_tail)
            .env("POLYCLAVE_BANG_PROBE", "EXPANDED")
            .output()
            .unwrap();
        assert!(bang_out.status.success());
        let bang_stdout = String::from_utf8(bang_out.stdout).unwrap();
        assert_eq!(
            bang_stdout.lines().collect::<Vec<_>>(),
            vec![
                format!("SCRIPT={}", bang_script.display()),
                "ARG1=!TEMP!".to_owned(),
                "ARG2=unmatched!arg".to_owned(),
                r"ARG3=dir\!POLYCLAVE_BANG_PROBE!\bang!dir".to_owned(),
                "LITERAL=!LOCAL_PROBE!".to_owned(),
            ]
        );
    }

    fn manual_reset_event(signaled: bool) -> OwnedHandle {
        owned(unsafe { CreateEventW(null(), 1, i32::from(signaled), null()) })
            .expect("CreateEventW should succeed")
    }

    #[test]
    fn failed_launch_without_job_evidence_is_unconfirmed() {
        let child = exited_child_handle();
        let wrong_job = manual_reset_event(true);
        let err = reap_failed_launch(&child, &wrong_job).unwrap_err();
        assert!(crate::is_stop_unconfirmed(&err));
        reap_failed_launch(&child, &kill_on_close_job().unwrap()).unwrap();
    }

    #[test]
    fn broker_drain_bound_and_snapshot_failure_cannot_report_success() {
        let job = kill_on_close_job().unwrap();
        let signalled = manual_reset_event(true);
        let err = drain_job_until(&job, &signalled, Instant::now()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        let invalid_job = manual_reset_event(false);
        let err = drain_job_until(&invalid_job, &signalled, Instant::now() + KILL_WAIT_TIMEOUT)
            .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(ERROR_INVALID_HANDLE as i32));
        drain_job_until(&job, &signalled, Instant::now() + KILL_WAIT_TIMEOUT).unwrap();
    }

    #[test]
    fn drain_waits_for_retained_member_handles_when_job_accounting_is_empty() {
        let job = kill_on_close_job().unwrap();
        let child = manual_reset_event(true);
        let retained = manual_reset_event(false);
        let err = drain_job_until_with(
            &job,
            Some(&child),
            HashMap::from([(77, retained)]),
            Instant::now() + std::time::Duration::from_millis(20),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);

        let signaled = manual_reset_event(true);
        drain_job_until_with(
            &job,
            Some(&child),
            HashMap::from([(77, signaled)]),
            Instant::now() + std::time::Duration::from_secs(60),
        )
        .unwrap();
    }

    #[test]
    fn wait_for_handle_reports_signaled_timeout_and_invalid_handle() {
        let event = manual_reset_event(false);
        let timeout_err = wait_for_handle(raw(&event), 10).unwrap_err();
        assert_eq!(timeout_err.kind(), io::ErrorKind::TimedOut);

        ok(unsafe { SetEvent(raw(&event)) }).unwrap();
        wait_for_handle(raw(&event), 10).unwrap();

        let invalid_err = wait_for_handle(null_mut(), 0).unwrap_err();
        assert_ne!(invalid_err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            invalid_err.raw_os_error(),
            Some(ERROR_INVALID_HANDLE as i32)
        );
    }

    #[test]
    fn collect_job_member_handles_preserves_openable_handles_and_first_error() {
        let first = manual_reset_event(false);
        let second = manual_reset_event(true);
        let first_raw = raw(&first);
        let second_raw = raw(&second);
        let mut results = vec![
            Ok(Some(first)),
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
            Ok(None),
            Ok(Some(second)),
            Err(io::Error::other("later failure")),
        ]
        .into_iter();
        let pids = [10usize, 20, 30, 40, 50];
        let (handles, first_err) =
            collect_job_member_handles(&pids, |_| results.next().expect("matching mock result"));
        assert_eq!(
            handles.iter().map(raw).collect::<Vec<_>>(),
            vec![first_raw, second_raw]
        );
        assert_eq!(
            first_err.expect("first error preserved").kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn wait_for_zero_active_processes_reports_timeout_and_query_error() {
        let timeout_err =
            wait_for_zero_active_processes(std::time::Duration::from_millis(20), || Ok(2))
                .unwrap_err();
        assert_eq!(timeout_err.kind(), io::ErrorKind::TimedOut);

        let query_err =
            wait_for_zero_active_processes(std::time::Duration::from_millis(20), || {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "query failed",
                ))
            })
            .unwrap_err();
        assert_eq!(query_err.kind(), io::ErrorKind::PermissionDenied);

        // The success case returns on the second query, so its deadline only has
        // to be long enough that descheduling cannot expire it first.
        let mut counts = [1u32, 0].into_iter();
        wait_for_zero_active_processes(std::time::Duration::from_secs(60), || {
            Ok(counts.next().unwrap_or(0))
        })
        .unwrap();
    }

    fn exited_child_handle() -> OwnedHandle {
        use std::os::windows::io::IntoRawHandle;

        let comspec = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
        let mut child = Command::new(comspec)
            .arg("/C")
            .arg("exit 0")
            .spawn()
            .expect("spawn COMSPEC");
        child.wait().expect("child exits");
        // `Child` keeps the process handle open after it is reaped, so the handle
        // is signalled while `TerminateProcess` reports `ERROR_ACCESS_DENIED`.
        unsafe { OwnedHandle::from_raw_handle(child.into_raw_handle()) }
    }

    #[test]
    fn try_kill_and_wait_returns_error_when_the_child_cannot_be_terminated_or_waited() {
        let mut managed = ManagedChild {
            child: Some(manual_reset_event(false)),
            job: None,
            stdin: None,
            stdout: None,
            retained: HashMap::new(),
        };
        let err = managed
            .try_kill_and_wait_with_timeout(std::time::Duration::from_millis(20))
            .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(ERROR_INVALID_HANDLE as i32));
        assert!(managed.child.is_none());
        // Re-running the teardown after a failed attempt stays an error-free no-op,
        // which is what `Drop` does on a half-consumed child.
        managed.try_kill_and_wait().unwrap();
    }

    #[test]
    fn try_kill_and_wait_returns_error_when_the_job_handle_cannot_be_queried() {
        let mut managed = ManagedChild {
            child: Some(manual_reset_event(true)),
            job: Some(manual_reset_event(false)),
            stdin: None,
            stdout: None,
            retained: HashMap::new(),
        };
        let err = managed.try_kill_and_wait().unwrap_err();
        assert!(err.raw_os_error().is_some());
        assert_ne!(err.kind(), io::ErrorKind::TimedOut);
        assert!(managed.child.is_none());
        assert!(managed.job.is_none());
    }

    #[test]
    fn try_kill_and_wait_succeeds_for_already_exited_child_and_empty_job() {
        let mut managed = ManagedChild {
            child: Some(exited_child_handle()),
            job: Some(kill_on_close_job().unwrap()),
            stdin: None,
            stdout: None,
            retained: HashMap::new(),
        };
        managed.try_kill_and_wait().unwrap();
        assert!(managed.child.is_none());
        assert!(managed.job.is_none());
    }

    #[test]
    fn is_windows_turn_mcp_image_excludes_polyclaved_without_argv() {
        assert!(super::is_windows_turn_mcp_image(&[
            r"C:\Program Files\Polyclave\polyclaved.exe".to_owned(),
        ]));
        assert!(super::is_windows_turn_mcp_image(&[
            r"C:\tools\mcp-server.exe".to_owned(),
        ]));
        assert!(!super::is_windows_turn_mcp_image(&[
            r"C:\Windows\System32\cmd.exe".to_owned(),
        ]));
    }
}
