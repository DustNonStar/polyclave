use crate::classify::CodexTurnEvidence;
use crate::runs::{
    change, load_attempt, load_run, reservation, BuildDirSweep, CacheTally, Result, RunManager,
    RunWork,
};
use polyclave_adapters::output::{
    contains_secret, diagnostic, launch_secrets, redact_complete, Redactor,
};
use polyclave_adapters::{
    agy_acp_reviewer, agy_acp_worker, claude_reviewer, claude_worker, codex_reviewer, codex_worker,
    dsh_reviewer, dsh_worker, mcode_acp_reviewer, mcode_acp_worker, parse_agy, parse_claude,
    parse_codex, parse_dsh, tmp_config_path, tmp_dsh_patch_path, tmp_worker_scratch_dir,
    vendor_capabilities, WorkerCommand, WorkerContext, WorkerIsolation,
};
use polyclave_os::{
    boot_epoch, canonical_real_path, create_private_dir, hard_stop_excludes_writers,
    is_stop_unconfirmed, spawn_supervised, SpawnSpec,
};
use polyclave_proto::{
    AgentEvent, ChangeTopic, EndReason, ReasoningEffort, RunDto, RunStatus, TurnDto, TurnMode,
    TurnStatus, Vendor, WriterCheck,
};
use polyclave_store::maintenance::MaintenanceResult;
use polyclave_store::run_telemetry::{
    InvocationSurface, Label, RunTelemetry, TelemetryContext, TelemetryError, TelemetryObserver,
};
use polyclave_store::{decode_enum, enum_value, now, Error, Store};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::HashMap,
    io::{BufRead, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(crate) type Active = HashMap<String, Arc<AtomicBool>>;
type EventSink = dyn Fn(&str, AgentEvent) + Send + Sync;
type CompletionSink = dyn Fn(String) + Send + Sync;
type FreeSpaceProbe = dyn Fn(&Path) -> std::io::Result<u64> + Send + Sync;
type StallConfigProvider = dyn Fn() -> crate::stall::StallWatchConfig + Send + Sync;
pub const DEFAULT_MIN_FREE_BYTES: u64 = 20_000_000_000;

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
pub fn free_space(path: &Path) -> std::io::Result<u64> {
    use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn statvfs(path: *const c_char, output: *mut c_void) -> c_int;
    }
    #[cfg(target_os = "macos")]
    type BlockCount = u32;
    #[cfg(not(target_os = "macos"))]
    type BlockCount = u64;
    // The first five fields are specified by POSIX; the remaining space accommodates
    // the platform-specific tail of struct statvfs.
    #[repr(C)]
    struct StatVfs {
        block_size: c_ulong,
        fragment_size: c_ulong,
        blocks: BlockCount,
        free_blocks: BlockCount,
        available_blocks: BlockCount,
        tail: [u64; 64],
    }
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "state path contains NUL")
    })?;
    let mut stat = std::mem::MaybeUninit::<StatVfs>::zeroed();
    // SAFETY: path is NUL-terminated and the aligned buffer exceeds both platform layouts.
    if unsafe { statvfs(path.as_ptr(), stat.as_mut_ptr().cast()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the buffer was zero-initialized and statvfs succeeded.
    let stat = unsafe { stat.assume_init() };
    Ok((stat.available_blocks as u64).saturating_mul(stat.fragment_size as u64))
}

#[cfg(windows)]
pub fn free_space(path: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let mut path: Vec<u16> = path.as_os_str().encode_wide().collect();
    if path.contains(&0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "state path contains NUL",
        ));
    }
    if !path.ends_with(&[b'\\' as u16]) && !path.ends_with(&[b'/' as u16]) {
        path.push(b'\\' as u16);
    }
    path.push(0);
    let mut available = 0;
    // SAFETY: path is NUL-terminated and available points to writable storage.
    if unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(available)
}

#[derive(Clone)]
pub struct TurnRunner {
    pub runs: RunManager,
    pub(crate) state: PathBuf,
    pub(crate) cache_dir: PathBuf,
    pub(crate) host: String,
    pub(crate) boot: String,
    supervisor: PathBuf,
    mcp_url: String,
    codex: PathBuf,
    codex_user_home: Option<PathBuf>,
    claude: PathBuf,
    agy: PathBuf,
    dsh: PathBuf,
    dsh_user_home: Option<PathBuf>,
    mcode: PathBuf,
    confinement: Option<Arc<dyn WorkerIsolation>>,
    active: Arc<Mutex<Active>>,
    idle: Arc<Condvar>,
    events: Arc<EventSink>,
    completion: Arc<Mutex<Option<Arc<CompletionSink>>>>,
    free_space: Arc<FreeSpaceProbe>,
    stall_config: Arc<StallConfigProvider>,
}

pub struct RunnerConfig {
    pub supervisor: PathBuf,
    pub mcp_url: String,
    pub codex: PathBuf,
    pub claude: PathBuf,
    pub worker_isolation: Option<Arc<dyn WorkerIsolation>>,
}

impl TurnRunner {
    #[cfg(test)]
    pub(crate) fn for_sweep_test(runs: RunManager, state: PathBuf) -> Self {
        let cache_dir = runs.cache_dir().to_path_buf();
        let active = Arc::new(Mutex::new(HashMap::new()));
        runs.git.register_run_cancels(Arc::downgrade(&active));
        Self {
            runs,
            state,
            cache_dir,
            host: "test".into(),
            boot: "test".into(),
            supervisor: "unused".into(),
            mcp_url: "unused".into(),
            codex: "unused".into(),
            codex_user_home: None,
            claude: "unused".into(),
            agy: "unused".into(),
            dsh: "unused".into(),
            dsh_user_home: None,
            mcode: "unused".into(),
            confinement: None,
            active,
            idle: Arc::new(Condvar::new()),
            events: Arc::new(|_, _| {}),
            completion: Arc::new(Mutex::new(None)),
            free_space: Arc::new(free_space),
            stall_config: Arc::new(crate::stall::StallWatchConfig::default),
        }
    }
    /// The daemon's sweep. A failed pass is logged as failed and returns
    /// nothing: what it achieved is unknown.
    pub fn sweep_build_caches(&self) -> Option<MaintenanceResult> {
        let start = Instant::now();
        let mut tally = CacheTally::default();
        match self.run_sweep_passes(&mut tally) {
            (Ok((worktrees, bytes)), Ok(build_dirs)) => {
                eprintln!(
                    "build cache sweep complete: duration_ms={} worktrees={worktrees} bytes={bytes} build_dirs_eligible={} build_dirs_removed={} build_dir_bytes={} build_dirs_kept={:?}",
                    start.elapsed().as_millis(),
                    build_dirs.eligible,
                    build_dirs.removed,
                    build_dirs.bytes,
                    build_dirs.kept,
                );
                if bytes > 0 || build_dirs.bytes > 0 {
                    self.runs.request_disk_measurement();
                }
                let busy = tally.busy || build_dirs.kept.contains_key("busy");
                let mut kept = build_dirs.kept;
                if tally.retained > 0 {
                    kept.insert("cache_retained", tally.retained);
                }
                if tally.empty > 0 {
                    *kept.entry("empty").or_default() += tally.empty;
                }
                let worktrees = worktrees - tally.empty;
                let kept: Vec<_> = kept.iter().map(|(why, n)| format!("{why}={n}")).collect();
                let eligible = worktrees + tally.retained + build_dirs.eligible - build_dirs.gone;
                let done = worktrees + build_dirs.removed - build_dirs.gone;
                Some(MaintenanceResult {
                    eligible: eligible as u64,
                    done: done as u64,
                    effect: bytes.saturating_add(build_dirs.bytes),
                    reason: (!kept.is_empty()).then(|| kept.join(",")),
                    // `BuildDirSweep::only_interrupted` over both passes.
                    partial: busy && done == eligible,
                })
            }
            (worktrees, build_dirs) => {
                eprintln!(
                    "build cache sweep failed: duration_ms={} worktrees={worktrees:?} build_dirs={build_dirs:?}",
                    start.elapsed().as_millis()
                );
                None
            }
        }
    }

    /// The daemon's removal of finished worktrees. A failed pass returns
    /// nothing: what it achieved is unknown.
    pub fn reclaim_worktrees(&self) -> Option<MaintenanceResult> {
        self.reclaim_worktrees_at(std::time::SystemTime::now())
    }

    /// [`Self::reclaim_worktrees`] with the time that retention is counted to.
    pub fn reclaim_worktrees_at(&self, now: std::time::SystemTime) -> Option<MaintenanceResult> {
        let start = Instant::now();
        match self
            .runs
            .reclaim_worktrees(now, Some(&self.active), &|_| {})
        {
            Ok(sweep) => {
                eprintln!(
                    "worktree reclaim complete: duration_ms={} eligible={} removed={} bytes={} kept={:?}",
                    start.elapsed().as_millis(),
                    sweep.eligible,
                    sweep.removed,
                    sweep.bytes,
                    sweep.kept,
                );
                if sweep.bytes > 0 {
                    self.runs.request_disk_measurement();
                }
                let partial = sweep.only_interrupted();
                let kept: Vec<_> = sweep
                    .kept
                    .iter()
                    .map(|(why, n)| format!("{why}={n}"))
                    .collect();
                Some(MaintenanceResult {
                    eligible: (sweep.eligible - sweep.gone) as u64,
                    done: (sweep.removed - sweep.gone) as u64,
                    effect: sweep.bytes,
                    reason: (!kept.is_empty()).then(|| kept.join(",")),
                    partial,
                })
            }
            Err(e) => {
                eprintln!(
                    "worktree reclaim failed: duration_ms={} {e:?}",
                    start.elapsed().as_millis()
                );
                None
            }
        }
    }

    /// The daemon's disk limit pass, see [`crate::runs::DiskLimit`]. A failed
    /// pass returns nothing.
    pub fn enforce_disk_limit(&self) -> Option<MaintenanceResult> {
        let now = std::time::SystemTime::now();
        match self
            .runs
            .enforce_disk_limit(now, &self.boot, Some(&self.active), || {})
        {
            Ok(sweep) => {
                if sweep.eligible > 0 {
                    eprintln!(
                        "disk limit: build_dirs_removed={} of {} bytes={}",
                        sweep.removed, sweep.eligible, sweep.bytes
                    );
                }
                let partial = sweep.only_interrupted();
                let kept: Vec<_> = sweep
                    .kept
                    .iter()
                    .map(|(why, n)| format!("{why}={n}"))
                    .collect();
                Some(MaintenanceResult {
                    eligible: sweep.eligible as u64,
                    done: sweep.removed as u64,
                    effect: sweep.bytes,
                    reason: (!kept.is_empty()).then(|| kept.join(",")),
                    partial,
                })
            }
            Err(e) => {
                eprintln!("disk limit pass failed: {e}");
                None
            }
        }
    }

    /// One pass over the exact-content caches and one over the Attempt build
    /// directories. A failure of either does not stop the other. The first
    /// result is the count and bytes of the exact-content caches.
    pub fn run_build_cache_sweep(&self) -> (Result<(usize, u64)>, Result<BuildDirSweep>) {
        self.run_sweep_passes(&mut CacheTally::default())
    }

    fn run_sweep_passes(
        &self,
        tally: &mut CacheTally,
    ) -> (Result<(usize, u64)>, Result<BuildDirSweep>) {
        let worktrees = self
            .active
            .lock()
            .map(|active| active.keys().cloned().collect::<Vec<_>>())
            .map_err(|_| Error::Closed)
            .and_then(|ids| {
                self.runs
                    .sweep_build_caches_excluding(&ids, &self.active, tally)
            });
        let build_dirs = self.runs.sweep_attempt_builds(
            std::time::SystemTime::now(),
            &self.boot,
            Some(&self.active),
            || {},
        );
        (worktrees, build_dirs)
    }
    pub fn new(
        runs: RunManager,
        state: &Path,
        host: String,
        config: RunnerConfig,
        events: impl Fn(&str, AgentEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        let state =
            canonical_real_path(state).map_err(|_| Error::Invalid("invalid state directory"))?;
        match create_private_dir(&state.join("tmp")) {
            Ok(()) => (),
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists
                    && state
                        .join("tmp")
                        .symlink_metadata()
                        .is_ok_and(|m| m.file_type().is_dir()) => {}
            _ => {
                return Err(Error::Invalid(
                    "cannot establish private temporary directory",
                ))
            }
        }
        let cache_dir = runs.cache_dir().to_path_buf();
        let stall_store = runs.store.clone();
        let active = Arc::new(Mutex::new(HashMap::new()));
        runs.git.register_run_cancels(Arc::downgrade(&active));
        Ok(Self {
            runs,
            state,
            cache_dir,
            host,
            boot: boot_epoch().map_err(|_| Error::Invalid("boot identity unavailable"))?,
            supervisor: config.supervisor,
            mcp_url: config.mcp_url,
            codex: config.codex,
            codex_user_home: None,
            claude: config.claude,
            agy: PathBuf::from("agy"),
            dsh: PathBuf::from("dsh"),
            dsh_user_home: None,
            mcode: PathBuf::from("mcode"),
            confinement: config.worker_isolation,
            active,
            idle: Arc::new(Condvar::new()),
            events: Arc::new(events),
            completion: Arc::new(Mutex::new(None)),
            free_space: Arc::new(free_space),
            stall_config: Arc::new(move || {
                let minutes = stall_store
                    .stall_limit_minutes()
                    .unwrap_or(crate::stall::DEFAULT_STALL_LIMIT_MINUTES);
                crate::stall::StallWatchConfig::from_limit_minutes(minutes)
            }),
        })
    }

    pub fn with_stall_config(mut self, config: crate::stall::StallWatchConfig) -> Self {
        self.stall_config = Arc::new(move || config);
        self
    }

    pub fn with_stall_config_provider(
        mut self,
        provider: impl Fn() -> crate::stall::StallWatchConfig + Send + Sync + 'static,
    ) -> Self {
        self.stall_config = Arc::new(provider);
        self
    }

    pub fn stall_watch_config(&self) -> crate::stall::StallWatchConfig {
        (self.stall_config)()
    }

    pub fn with_free_space_probe(
        mut self,
        probe: impl Fn(&Path) -> std::io::Result<u64> + Send + Sync + 'static,
    ) -> Self {
        self.free_space = Arc::new(probe);
        self
    }

    pub fn check_free_space(&self) -> Result<()> {
        let threshold = self.runs.min_free_bytes()?;
        let free = (self.free_space)(&self.state).map_err(|e| {
            Error::Refused(format!("cannot determine state volume free space: {e}"))
        })?;
        if free < threshold {
            return Err(Error::Refused(format!(
                "state volume has {free} free bytes; dispatch requires {threshold} bytes"
            )));
        }
        let cache_probe = crate::worktree::existing_ancestor(&self.cache_dir);
        if cache_probe != self.state {
            let cache_free = (self.free_space)(cache_probe).map_err(|e| {
                Error::Refused(format!("cannot determine cache volume free space: {e}"))
            })?;
            if cache_free < threshold {
                return Err(Error::Refused(format!(
                    "cache volume has {cache_free} free bytes; dispatch requires {threshold} bytes"
                )));
            }
        }
        Ok(())
    }

    /// Preserve admission replay while rejecting a new dispatch before it creates a Run.
    pub fn check_new_dispatch(&self, request: &crate::runs::RunRequest) -> Result<()> {
        let exists = self.runs.store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE hub_session_id=?1 AND request_id=?2)",
                params![request.hub_session_id, request.request_id],
                |row| row.get::<_, bool>(0),
            )?)
        })?;
        if !exists {
            self.runs.store.ensure_writable()?;
            self.check_free_space()?;
            self.runs.check_disk_limit(std::time::SystemTime::now())?;
        }
        Ok(())
    }

    pub fn set_completion_sink(&self, sink: Option<Arc<CompletionSink>>) {
        *self.completion.lock().unwrap() = sink;
    }

    /// Waits up to `timeout` for all active Worker turn threads to exit and settle.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let Ok(mut jobs) = self.active.lock() else {
            return true;
        };
        while !jobs.is_empty() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (guard, _) = match self.idle.wait_timeout(jobs, remaining) {
                Ok(res) => res,
                Err(_) => return true,
            };
            jobs = guard;
        }
        true
    }

    /// Use an explicit user Codex home for isolated-home provisioning instead
    /// of reading the ambient CODEX_HOME/HOME environment.
    pub fn with_codex_user_home(mut self, home: PathBuf) -> Self {
        self.codex_user_home = Some(home);
        self
    }

    pub fn with_agy(mut self, path: PathBuf) -> Self {
        self.agy = path;
        self
    }

    pub fn with_dsh(mut self, path: PathBuf) -> Self {
        self.dsh = path;
        self
    }

    /// Use an explicit user DSH home for headless-profile preservation instead
    /// of reading the ambient DSH_HOME/HOME environment.
    pub fn with_dsh_user_home(mut self, home: PathBuf) -> Self {
        self.dsh_user_home = Some(home);
        self
    }

    pub fn with_mcode(mut self, path: PathBuf) -> Self {
        self.mcode = path;
        self
    }

    pub fn with_isolation(mut self, isolation: Option<Arc<dyn WorkerIsolation>>) -> Self {
        self.confinement = isolation;
        self
    }

    /// Snapshot the registry, not Run statuses: an in-flight revision may
    /// still be preparing. No new registration can pass the fence after this
    /// lock is taken. Reuse normal cancellation, including MCP revocation.
    pub fn cancel_for_shutdown(&self) -> Result<()> {
        self.runs.close_admission();
        let ids: Vec<_> = self
            .active
            .lock()
            .map_err(|_| Error::Closed)?
            .keys()
            .cloned()
            .collect();
        for id in ids {
            // A Worker may already have settled between the snapshot and Stop.
            if let Err(err) = self.cancel(&id) {
                if !matches!(err, Error::ConflictError) {
                    eprintln!("Worker cancellation requires recovery: {id}");
                }
            }
        }
        Ok(())
    }

    pub fn cancel(&self, id: &str) -> Result<()> {
        let jobs = self.active.lock().map_err(|_| Error::Closed)?;
        let cancel = jobs.get(id).ok_or(Error::ConflictError)?;
        cancel.store(true, Ordering::Release);
        let id = id.to_owned();
        self.runs.store.write(move |db| {
            db.execute(
                "UPDATE turns SET mcp_revoked=1
                 WHERE run_id=?1 AND status='running' AND mode!='consult'",
                [id],
            )?;
            Ok(())
        })?;
        Ok(())
    }

    /// Wait for a revoked broker call to finish its Git cleanup. The runner
    /// settles the Worker independently of this publication barrier.
    pub fn wait_for_cancelled_staging(&self, id: &str) -> Result<()> {
        let run = self.runs.get(id)?;
        if crate::runs::uses_host_staging(run.vendor) {
            self.runs
                .git
                .with_repo(Path::new(&run.repo_cwd), |_| Ok(()))
                .map_err(|_| Error::Invalid("Cannot confirm host staging has stopped"))?;
        }
        Ok(())
    }

    /// Reserve only the Run ID under the activity lock. Disk checks, Git,
    /// and the admission/deletion gate can all block. Cancellation and idle
    /// tracking must see the reservation throughout that work.
    fn reserve(&self, id: &str) -> Result<Arc<Slot>> {
        let mut jobs = self.active.lock().map_err(|_| Error::Closed)?;
        self.runs.ensure_accepting()?;
        if jobs.contains_key(id) {
            return Err(Error::BusyError);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        jobs.insert(id.into(), cancel.clone());
        Ok(Arc::new(Slot {
            active: self.active.clone(),
            idle: self.idle.clone(),
            id: id.into(),
            cancel,
        }))
    }

    pub fn schedule(
        &self,
        id: &str,
        mode: TurnMode,
        text: String,
    ) -> Result<std::thread::JoinHandle<Result<RunDto>>> {
        let result = self.try_schedule(id, mode, text);
        if mode == TurnMode::Start && result.is_err() {
            let id = id.to_owned();
            self.runs.store.write(move |db| {
                reservation::interrupt_pending(
                    db,
                    &id,
                    "Scheduling failed before dispatch; safe to retry",
                )
            })?;
        }
        result
    }

    fn try_schedule(
        &self,
        id: &str,
        mode: TurnMode,
        text: String,
    ) -> Result<std::thread::JoinHandle<Result<RunDto>>> {
        let slot = self.reserve(id)?;
        self.check_free_space()?;
        // Only a new Run. Retries, chat and corrections go on.
        if mode == TurnMode::Start {
            self.runs.check_disk_limit(std::time::SystemTime::now())?;
        }
        let work = self.runs.begin(id, mode)?;
        let allow_correction = matches!(
            mode,
            TurnMode::Start | TurnMode::Retry | TurnMode::Correction
        );
        self.spawn_turn(slot, work, mode, text, allow_correction)
    }

    /// A PR-gate revision: the new Attempt is created from the previous
    /// Attempt's R1-verified SHA, then a Worker turn runs inside it.
    pub fn schedule_revision(
        &self,
        id: &str,
        text: String,
    ) -> Result<std::thread::JoinHandle<Result<RunDto>>> {
        let slot = self.reserve(id)?;
        self.check_free_space()?;
        let work = self.runs.begin_revision(id)?;
        self.spawn_turn(slot, work, TurnMode::WorkerChat, text, true)
    }

    fn spawn_turn(
        &self,
        slot: Arc<Slot>,
        work: RunWork,
        mode: TurnMode,
        text: String,
        allow_correction: bool,
    ) -> Result<std::thread::JoinHandle<Result<RunDto>>> {
        let runner = self.clone();
        let attempt = work.attempt.clone();
        // Retain our reference through spawn-error compensation. The last
        // owner releases the reservation exactly once on every exit path.
        let worker = slot.clone();
        match std::thread::Builder::new()
            .name("polyclave-turn".into())
            .spawn(move || runner.execute(work, mode, text, &worker.cancel, allow_correction))
        {
            Ok(thread) => Ok(thread),
            Err(_) => {
                let _ = self.runs.interrupt_unstarted_attempt(attempt);
                Err(Error::Closed)
            }
        }
    }

    pub fn marker(&self, id: i64) -> PathBuf {
        self.state.join("tmp").join(format!("turn-{id}.released"))
    }

    fn execute(
        &self,
        mut work: RunWork,
        mut mode: TurnMode,
        mut prompt: String,
        cancel: &AtomicBool,
        allow_correction: bool,
    ) -> Result<RunDto> {
        loop {
            let token = Uuid::new_v4().simple().to_string();
            let input = worker_instructions(&work, &prompt);
            // PR revisions also use worker_chat, but have their own fresh Attempt.
            let input = if mode == TurnMode::WorkerChat
                && self.runs.guard_prelaunch(
                    &work.attempt,
                    self.runs.attempt_has_receipt(work.attempt.id),
                )? {
                format!(
                    "Run: {}\nAttempt branch: {}\nDiscussion only: this Attempt already has an accepted receipt. Do not edit, commit, stage or submit another result. Completion status cannot change here. A new delivery requires a separately authorized Attempt within budget.\n\n{prompt}",
                    work.run.id, work.attempt.branch
                )
            } else {
                input
            };
            let turn = self
                .runs
                .guard_prelaunch(&work.attempt, self.prepare(&work, mode, &token))?;
            let outcome = self.run_process(&work, turn, &token, input, cancel);
            let release = self.release_present(turn);
            let never_started = !outcome.unconfirmed && matches!(release, Ok(false));
            let step = (|| -> Result<Option<RunDto>> {
                if let Some(detail) = &outcome.detail {
                    let rid = work.run.id.clone();
                    let detail = detail.clone();
                    self.runs.store.write(move |db| {
                        change(
                            db,
                            ChangeTopic::Inbox,
                            &rid,
                            &serde_json::json!({"warning": detail}),
                        )
                    })?;
                }
                let (end, mut writer) = outcome.evidence(release?);
                if self.runs.attempt_has_possible_writer(work.attempt.id)? {
                    writer = WriterCheck::Possible;
                }
                if end == EndReason::Exit && writer != WriterCheck::Possible && allow_correction {
                    self.revoke(turn)?;
                    let verdict = self.runs.verdict(&work, writer, Some(turn))?;
                    // Asking the model again cannot repair the network. Such a
                    // turn settles as interrupted and waits for a manual retry.
                    let retryable = !outcome.infrastructure
                        && verdict.detail.as_deref() == Some(crate::classify::RETRYABLE_DETAIL);
                    if retryable
                        && work.attempt.corrections < 2
                        && !cancel.load(Ordering::Acquire)
                        && self.runs.ensure_accepting().is_ok()
                    {
                        let id = work.attempt.id;
                        let exit = outcome.code;
                        let clear_stale_thread =
                            exit != Some(0) && work.attempt.agent_thread_id.is_some();
                        self.runs.store.write(move |db|{
                            let stamp=now(db)?;
                            db.execute("UPDATE turns SET status=?2,end_reason='exit',writer_check='excluded',exit_code=?3,ended_at=?4 WHERE id=?1",
                                params![turn,if exit==Some(0){"completed"}else{"failed"},exit,stamp])?;
                            db.execute(
                                "UPDATE attempts SET corrections=corrections+1,
                                    agent_thread_id=CASE WHEN ?2 THEN NULL ELSE agent_thread_id END
                                 WHERE id=?1",
                                params![id, clear_stale_thread],
                            )?;
                            change(db,ChangeTopic::Turn,&turn.to_string(),&load_turn(db,turn)?)?;
                            change(db,ChangeTopic::Attempt,&id.to_string(),&load_attempt(db,id)?)
                        })?;
                        self.remove_turn_files(turn)?;
                        return Ok(None);
                    }
                }
                self.finish(turn, Some(&work), end, writer, &outcome)
                    .map(Some)
            })();
            match step {
                Ok(Some(run)) => return Ok(run),
                Ok(None) => {
                    work = self.runs.guard_prelaunch(
                        &work.attempt,
                        self.runs.old_work(&work.run.id, work.attempt.id),
                    )?;
                    mode = TurnMode::Correction;
                    prompt = correction_prompt(work.review_only, &outcome.denied_tools);
                    continue;
                }
                Err(err) => {
                    let _ = self.revoke(turn);
                    // Strip credentials even if the store is down. A failed
                    // terminal transaction must leave release proof for restart.
                    let _ = self.remove_turn_overlays(turn);
                    let rid = work.run.id.clone();
                    let aid = work.attempt.id;
                    let number = work.attempt.attempt_no;
                    let settled = self.runs.store.write(move |db| {
                        let stamp = now(db)?;
                        let existing_possible: bool = db
                            .query_row(
                                "SELECT EXISTS(SELECT 1 FROM turns WHERE attempt_id=?1 AND mode!='consult' AND writer_check='possible')",
                                [aid],
                                |r| r.get(0),
                            )
                            .unwrap_or(true);
                        let (end, writer, attempt_status, run_status) =
                            if never_started && !existing_possible {
                                ("never_started", "excluded", "interrupted", "interrupted")
                            } else {
                                ("host_lost", "possible", "cancelled", "needs_review")
                            };
                        let changed = db.execute(
                            "UPDATE turns SET status='interrupted',end_reason=?3,writer_check=?4,mcp_revoked=1,ended_at=?2
                             WHERE id=?1 AND status='running'",
                            params![turn, stamp, end, writer],
                        )?;
                        // Cleanup or sync can also fail *after* settlement.
                        if changed == 0 {
                            return Ok(());
                        }
                        change(db, ChangeTopic::Turn, &turn.to_string(), &load_turn(db, turn)?)?;
                        db.execute(
                            "UPDATE attempts SET status=?3,ended_at=COALESCE(ended_at,?2) WHERE id=?1 AND status='running'",
                            params![aid, stamp, attempt_status],
                        )?;
                        change(db, ChangeTopic::Attempt, &aid.to_string(), &load_attempt(db, aid)?)?;
                        db.execute(
                            "UPDATE runs SET status=?4,detail='host error during turn finalization',updated_at=?2
                             WHERE id=?1 AND status='running' AND current_attempt=?3",
                            params![rid, stamp, number, run_status],
                        )?;
                        let run = load_run(db, &rid)?;
                        if never_started && run.current_attempt == number {
                            reservation::release_unstarted(db, &run)?;
                        }
                        change(db, ChangeTopic::Run, &rid, &run)
                    });
                    if settled.is_ok() {
                        let _ = remove(&self.marker(turn));
                    }
                    return Err(err);
                }
            }
        }
    }

    fn prepare(&self, work: &RunWork, mode: TurnMode, token: &str) -> Result<i64> {
        let (instance, boot, token) = (self.host.clone(), self.boot.clone(), token.to_owned());
        let id = work.run.id.clone();
        let session = work.run.worker_session_id.clone();
        let aid = work.attempt.id;
        let number = work.attempt.attempt_no;
        self.runs.store.write(move|db|{
            let r=load_run(db,&id)?;
            if r.status!=RunStatus::Running || r.current_attempt!=number{return Err(Error::ConflictError);}
            let claimed = db.execute(
                "UPDATE attempts SET status='running',ended_at=NULL
                 WHERE id=?1 AND run_id=?2 AND attempt_no=?3 AND status IN ('prepared','running','interrupted')",
                params![aid,id,number],
            )?;
            if claimed != 1 {return Err(Error::ConflictError);}
            db.execute("INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                VALUES(?1,?2,?3,?4,'running','prepared',?5,?6,?7,?8)",
                params![session,id,aid,enum_value(mode)?,instance,boot,token,now(db)?])?;
            let turn=db.last_insert_rowid();
            change(db,ChangeTopic::Attempt,&aid.to_string(),&load_attempt(db,aid)?)?;
            change(db,ChangeTopic::Turn,&turn.to_string(),&load_turn(db,turn)?)?;
            Ok(turn)
        })
    }

    /// Runs the turn's process and then stores its usage telemetry. Telemetry
    /// reads the finished outcome and cannot change it.
    fn run_process(
        &self,
        work: &RunWork,
        turn: i64,
        token: &str,
        prompt: String,
        cancel: &AtomicBool,
    ) -> Exit {
        let mut telemetry = None;
        let outcome = self.supervise(work, turn, token, prompt, cancel, &mut telemetry);
        // Without a release marker no vendor process ran.
        let ran = outcome.unconfirmed || !matches!(self.release_present(turn), Ok(false));
        if let Some(telemetry) = telemetry.filter(|_| ran) {
            let telemetry = telemetry.finish(&outcome);
            let stored = self.runs.store.record_run_usage_telemetry(
                &work.run.id,
                work.attempt.attempt_no,
                turn,
                work.run.vendor,
                &telemetry,
            );
            if stored.is_err() {
                eprintln!("warning: usage telemetry of turn {turn} was not stored");
            }
        }
        outcome
    }

    fn supervise(
        &self,
        work: &RunWork,
        turn: i64,
        token: &str,
        prompt: String,
        cancel: &AtomicBool,
        telemetry: &mut Option<TurnTelemetry>,
    ) -> Exit {
        if cancel.load(Ordering::Acquire) || self.runs.ensure_accepting().is_err() {
            return Exit::cancelled();
        }
        // Registered before any vendor configuration can grant access to it.
        if !work.review_only {
            if let Err(err) = crate::worktree::prepare_attempt_build(
                &self.state,
                &work.workspace.cwd,
                &work.run.id,
                work.attempt.attempt_no,
                &self.boot,
            ) {
                return Exit::error(format!("Attempt build directory unavailable: {err}"));
            }
        }
        let command = match self.command(work, turn, token) {
            Ok(c) => c,
            Err(
                err @ (polyclave_adapters::Error::IsolationUnavailable(_)
                | polyclave_adapters::Error::ResumeIncomplete
                | polyclave_adapters::Error::PrivateHome
                | polyclave_adapters::Error::LoginNeedsRelink
                | polyclave_adapters::Error::LoginUnavailable
                | polyclave_adapters::Error::UnsupportedReasoningEffort { .. }
                | polyclave_adapters::Error::DshProfileUnreadable
                | polyclave_adapters::Error::DshModelConfigUnresolved
                | polyclave_adapters::Error::BuildDirectoryMissing),
            ) => {
                return Exit::error(err.to_string());
            }
            Err(_) => return Exit::error("worker configuration unavailable"),
        };
        let Some(secrets) = launch_secrets(token, &command.env) else {
            return Exit::error("worker output protection unavailable");
        };
        let material = secrets.clone();
        let Ok(_guard) = self
            .runs
            .store
            .guard_turn_output(turn, move |v| !contains_secret(v, &material))
        else {
            return Exit::error("worker output protection unavailable");
        };
        let turn_scope = polyclave_adapters::new_turn_scope();
        let env = {
            let mut env = command.env;
            env.push((
                std::ffi::OsString::from(polyclave_os::TURN_SCOPE_ENV),
                std::ffi::OsString::from(&turn_scope),
            ));
            env
        };
        let spec = SpawnSpec {
            supervisor: self.supervisor.clone(),
            worker: command.executable,
            args: command.args,
            cwd: command.cwd,
            env,
            released: self.marker(turn),
        };
        // Configuration (including the isolation adapter) can also block.
        if cancel.load(Ordering::Acquire) {
            return Exit::cancelled();
        }
        let mut wrapper = match spawn_supervised(&spec) {
            Ok(s) => s,
            Err(err) if is_stop_unconfirmed(&err) => {
                return Exit::unconfirmed("worker supervisor stop unconfirmed during startup");
            }
            Err(_) => return Exit::error("worker supervisor did not become ready"),
        };
        let identity = wrapper.identity().clone();
        let authorized = self.runs.store.write(move |db| {
            let changed = db.execute(
                "UPDATE turns SET phase='authorized',os_proc_id=?2,proc_started_at=?3
                WHERE id=?1 AND phase='prepared' AND status='running' AND mcp_revoked=0
                  AND EXISTS(SELECT 1 FROM attempts a JOIN runs r ON r.id=a.run_id
                     WHERE a.id=turns.attempt_id AND r.id=turns.run_id AND a.attempt_no=r.current_attempt
                       AND a.status='running' AND r.status='running')",
                params![turn, identity.pid.to_string(), identity.started_at],
            )?;
            if changed != 1 {
                return Err(Error::ConflictError);
            }
            change(
                db,
                ChangeTopic::Turn,
                &turn.to_string(),
                &load_turn(db, turn)?,
            )
        });
        if authorized.is_err() {
            if let Err(err) = wrapper.try_kill_and_wait() {
                if is_stop_unconfirmed(&err) {
                    return Exit::unconfirmed(
                        "could not confirm supervisor stop after authorization failure",
                    );
                }
            }
            return Exit::error("could not authorize supervisor");
        }
        if cancel.load(Ordering::Acquire) || self.runs.ensure_accepting().is_err() {
            let cancelled = wrapper.cancel();
            let waited = wrapper.wait();
            if let Err(err) = cancelled.and(waited) {
                let killed = wrapper.try_kill_and_wait();
                if is_stop_unconfirmed(&err) || killed.as_ref().is_err_and(is_stop_unconfirmed) {
                    return Exit::unconfirmed(
                        "worker supervisor stop unconfirmed after cancellation",
                    );
                }
            }
            return Exit::cancelled();
        }
        let stdin_input = prompt.as_bytes();
        let started = Instant::now();
        if wrapper.go(stdin_input).is_err() {
            wrapper.kill_and_wait();
            return Exit::unconfirmed("could not confirm worker release or stop");
        }
        let stdout = wrapper.take_stdout();
        let stderr = wrapper.take_stderr();
        let (events, receiver) = std::sync::mpsc::sync_channel(256);
        let vendor = work.run.vendor;
        let (telemetry, reader_open) = {
            let (reader_open, reader_done) = std::sync::mpsc::channel::<()>();
            let telemetry = telemetry.insert(TurnTelemetry {
                observer: Arc::new(Mutex::new(telemetry_observer(work))),
                reader_done,
                started,
                ended: None,
                secrets: secrets.clone(),
            });
            (telemetry, reader_open)
        };
        let observer = telemetry.observer.clone();
        let stdout_secrets = secrets.clone();
        let stall_secrets = secrets.clone();
        let output_seq = Arc::new(AtomicU64::new(0));
        let stdout_output_seq = output_seq.clone();
        let stderr_output_seq = output_seq.clone();
        let stall_probe = crate::stall::OsStallProbe::new(
            Some(turn_scope),
            Some(identity.pid),
            work.workspace.cwd.clone(),
            work.id.run.repo.clone(),
        );
        let reader_scope = stall_probe.scope();
        // The CLI's own failure report (e.g. Claude's "Not logged in") arrives on
        // stdout, not stderr; keep the last one so a failed turn is diagnosable.
        let reported_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let reader_error = reported_error.clone();
        let codex_turn = Arc::new(Mutex::new(CodexTurnEvidence::default()));
        let reader_codex_turn = codex_turn.clone();
        let reported_denied_tools: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let reader_denied = reported_denied_tools.clone();
        let reader_thread = if let Some(mut stdout) = stdout {
            Some(std::thread::spawn(move || {
                // Closed when this thread ends, whichever way it ends.
                let _reader_open = reader_open;
                let mut text = String::new();
                let mut answer = Redactor::default();
                let mut reasoning = Redactor::default();
                let mut pending_end = false;
                loop {
                    text.clear();
                    let read = (&mut stdout).take(1024 * 1024 + 1).read_line(&mut text);
                    match read {
                        Ok(0) if pending_end => {
                            return Some((
                                answer.finish(&stdout_secrets),
                                reasoning.finish(&stdout_secrets),
                            ));
                        }
                        Ok(0) | Err(_) => break,
                        Ok(n) if n > 1024 * 1024 && !text.ends_with('\n') => {
                            reader_scope.capture_baseline();
                            stdout_output_seq.fetch_add(1, Ordering::Release);
                            let mut byte = [0_u8; 1];
                            while matches!(stdout.read(&mut byte), Ok(1)) && byte[0] != b'\n' {}
                            continue;
                        }
                        Ok(_) => {
                            reader_scope.capture_baseline();
                            stdout_output_seq.fetch_add(1, Ordering::Release);
                        }
                    }
                    if stdout_secrets.iter().any(|s| text.contains(s)) {
                        continue;
                    }
                    if let Ok(mut observer) = observer.lock() {
                        observer.observe_line(&text, unix_ms());
                    }
                    let reported = reported_worker_error(&text);
                    if vendor == Vendor::Codex {
                        if let Ok(frame) = serde_json::from_str(&text) {
                            let message = reported
                                .as_deref()
                                .map(|message| diagnostic(message, &stdout_secrets));
                            if let Ok(mut turn) = reader_codex_turn.lock() {
                                turn.observe(&frame, message.as_deref());
                            }
                        }
                    }
                    if let Some(message) = reported {
                        if let Ok(mut slot) = reader_error.lock() {
                            *slot = redact_stderr_tail(&message, &stdout_secrets);
                        }
                    }
                    if let Some(labels) = reported_denied_tool_calls(&text) {
                        if let Ok(mut slot) = reader_denied.lock() {
                            for raw in labels {
                                if slot.len() >= MAX_REFUSED_CALLS_IN_PROMPT {
                                    break;
                                }
                                let clean = sanitize_refused_tool_label(&raw, &stdout_secrets);
                                if !clean.is_empty() && !slot.contains(&clean) {
                                    slot.push(clean);
                                }
                            }
                        }
                    }
                    let ev = match vendor {
                        Vendor::Codex => parse_codex(&text),
                        Vendor::Claude => parse_claude(&text),
                        Vendor::Agy | Vendor::Mcode => parse_agy(&text),
                        Vendor::Dsh => parse_dsh(&text),
                    };
                    let Some(mut ev) = ev else { continue };
                    match &mut ev {
                        AgentEvent::Session { id } => {
                            if stdout_secrets.iter().any(|s| id.contains(s)) {
                                continue;
                            }
                        }
                        AgentEvent::TextDelta { text } => {
                            pending_end = false;
                            *text = answer.push(text, &stdout_secrets);
                            if text.is_empty() {
                                continue;
                            }
                        }
                        AgentEvent::ReasoningDelta { text } => {
                            pending_end = false;
                            *text = reasoning.push(text, &stdout_secrets);
                            if text.is_empty() {
                                continue;
                            }
                        }
                        // A native success frame can precede a failing
                        // process exit. Release a possible prefix only once
                        // EOF and the actual process result agree.
                        AgentEvent::Finished { success: true }
                            if answer.has_pending() || reasoning.has_pending() =>
                        {
                            pending_end = true;
                            continue;
                        }
                        AgentEvent::Finished { .. } => pending_end = false,
                    }
                    if events.send(ev).is_err() {
                        break;
                    }
                }
                None
            }))
        } else {
            drop(events);
            None
        };
        let stderr_thread = stderr.map(|stderr| {
            std::thread::spawn(move || {
                read_stderr_with_activity(stderr, &secrets, || {
                    stderr_output_seq.fetch_add(1, Ordering::Release);
                })
            })
        });
        let mut stall_watcher = crate::stall::StallWatcher::new((self.stall_config)(), stall_probe);
        let mut seen_output_seq = 0u64;
        loop {
            if cancel.load(Ordering::Acquire) {
                let cancelled = wrapper.cancel();
                if wrapper.wait().is_err() || cancelled.is_err() {
                    wrapper.kill_and_wait();
                    return Exit::unconfirmed("worker stop unconfirmed after cancellation");
                }
                return Exit::cancelled();
            }
            match receiver.recv_timeout(Duration::from_millis(15)) {
                Ok(ev) => {
                    self.emit(work, ev);
                    seen_output_seq = output_seq.load(Ordering::Acquire);
                    stall_watcher.on_output(Instant::now());
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    std::thread::park_timeout(Duration::from_millis(10))
                }
                Err(_) => (),
            }
            let current_seq = output_seq.load(Ordering::Acquire);
            if current_seq != seen_output_seq {
                seen_output_seq = current_seq;
                stall_watcher.on_output(Instant::now());
            } else if let Some(action) = stall_watcher.poll(Instant::now()) {
                let command_line = crate::stall::redact_command_line(
                    &action.target.command_line,
                    &work.workspace.cwd,
                    &self.state,
                    &stall_secrets,
                );
                let record = crate::stall::StuckCommandRecord {
                    run_id: work.run.id.clone(),
                    turn_id: turn,
                    command_line,
                    pid: action.target.pid,
                    duration_stuck_secs: action.duration_stuck.as_secs(),
                    ended: action.ended,
                };
                let _ = crate::stall::record_stuck_command(
                    &self.runs.store,
                    &work.run.hub_session_id,
                    &record,
                );
            }
            match wrapper.try_wait() {
                Ok(Some(code)) => {
                    telemetry.ended = Some(Instant::now());
                    // A full queue can block the reader. Keep receiving until
                    // it closes its sender, but do not wait indefinitely for a
                    // descendant that still holds the stdout pipe open.
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                        match receiver.recv_timeout(remaining) {
                            Ok(ev) => self.emit(work, ev),
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                                if let Some((answer, thought)) =
                                    reader_thread.and_then(|h| h.join().ok()).flatten()
                                {
                                    let success = code == 0 && !cancel.load(Ordering::Acquire);
                                    if success {
                                        if !answer.is_empty() {
                                            self.emit(work, AgentEvent::TextDelta { text: answer })
                                        }
                                        if !thought.is_empty() {
                                            self.emit(
                                                work,
                                                AgentEvent::ReasoningDelta { text: thought },
                                            )
                                        }
                                    }
                                    self.emit(work, AgentEvent::Finished { success });
                                }
                                break;
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                        }
                    }
                    let mut infrastructure = false;
                    let detail = if code != 0 {
                        let stderr = stderr_thread
                            .and_then(|handle| handle.join().ok())
                            .unwrap_or_default();
                        let cause = if vendor == Vendor::Codex {
                            codex_turn.lock().ok().and_then(|turn| {
                                turn.infrastructure_error(&stderr)
                                    .and_then(format_diagnostic)
                            })
                        } else {
                            None
                        };
                        infrastructure = cause.is_some();
                        cause
                            .or_else(|| format_diagnostic(&stderr))
                            .or_else(|| reported_error.lock().ok().and_then(|slot| slot.clone()))
                            .map(|tail| format!("worker exited with status {code}: {tail}"))
                    } else {
                        None
                    };
                    let denied_tools = reported_denied_tools
                        .lock()
                        .ok()
                        .map(|slot| slot.clone())
                        .unwrap_or_default();
                    return Exit {
                        code: Some(code),
                        unconfirmed: false,
                        cancelled: false,
                        detail,
                        infrastructure,
                        denied_tools,
                    };
                }
                Ok(None) => (),
                Err(_) => {
                    wrapper.kill_and_wait();
                    return Exit::unconfirmed("worker exit status unavailable");
                }
            }
        }
    }

    fn emit(&self, work: &RunWork, event: AgentEvent) {
        if let AgentEvent::Session { id } = &event {
            let (aid, id) = (work.attempt.id, id.clone());
            let _ = self.runs.store.write(move |db| {
                db.execute(
                    "UPDATE attempts SET agent_thread_id=?2 WHERE id=?1",
                    params![aid, id],
                )?;
                change(
                    db,
                    ChangeTopic::Attempt,
                    &aid.to_string(),
                    &load_attempt(db, aid)?,
                )
            });
        }
        (self.events)(&work.run.id, event);
    }

    /// The vendor command. A writable one is refused unless it builds in the
    /// Attempt's host directory: the adapters leave `CARGO_TARGET_DIR` alone
    /// when that directory is gone, and the build would land in the worktree.
    fn command(
        &self,
        work: &RunWork,
        turn: i64,
        token: &str,
    ) -> std::result::Result<WorkerCommand, polyclave_adapters::Error> {
        let command = self.vendor_command(work, turn, token)?;
        if !work.review_only {
            let build = polyclave_adapters::attempt_build_target(&self.state, &work.workspace.cwd);
            let builds_there = build.is_some_and(|build| {
                command.env.iter().any(|(key, value)| {
                    key == "CARGO_TARGET_DIR" && Path::new(value).starts_with(&build)
                })
            });
            if !builds_there {
                return Err(polyclave_adapters::Error::BuildDirectoryMissing);
            }
        }
        Ok(command)
    }

    fn vendor_command(
        &self,
        work: &RunWork,
        turn: i64,
        token: &str,
    ) -> std::result::Result<WorkerCommand, polyclave_adapters::Error> {
        let ctx = WorkerContext {
            executable: match work.run.vendor {
                Vendor::Codex => &self.codex,
                Vendor::Claude => &self.claude,
                Vendor::Agy => &self.agy,
                Vendor::Dsh => &self.dsh,
                Vendor::Mcode => &self.mcode,
            },
            state_dir: &self.state,
            worktree: &work.workspace.cwd,
            staging: &work.workspace.staging,
            primary_repo: &work.id.run.repo,
            final_mirror: &work.id.run.mirror,
            mcp_url: &self.mcp_url,
            turn_id: turn,
            token,
            model: work.run.model.as_deref(),
            reasoning_effort: worker_effort(work.run.vendor, work.reasoning_effort),
            codex_service_tier: if work.run.vendor == Vendor::Codex {
                usable_codex_service_tier(self.runs.store.codex_service_tier())
            } else {
                None
            },
            thread: work.attempt.agent_thread_id.as_deref(),
        };
        let isolation = self.confinement.as_deref();
        if vendor_capabilities(work.run.vendor).requires_external_isolation && isolation.is_none() {
            return Err(polyclave_adapters::Error::IsolationUnavailable(
                work.run.vendor,
            ));
        }
        match work.run.vendor {
            Vendor::Codex => match (work.review_only, self.codex_user_home.as_deref()) {
                (true, Some(home)) => {
                    polyclave_adapters::codex_reviewer_from(&ctx, isolation, Some(home))
                }
                (true, None) => codex_reviewer(&ctx, isolation),
                (false, Some(home)) => polyclave_adapters::codex_worker_from(&ctx, Some(home)),
                (false, None) => codex_worker(&ctx),
            },
            Vendor::Claude => {
                if let Some(thread_id) = work.attempt.agent_thread_id.as_deref() {
                    let previous = self.runs.store.read(|db| {
                        let id = db.query_row(
                            "SELECT id FROM attempts WHERE run_id=?1 AND attempt_no=?2-1 AND agent_thread_id=?3",
                            params![work.run.id, work.attempt.attempt_no, thread_id],
                            |row| row.get(0),
                        ).optional()?;
                        id.map(|id| load_attempt(db, id)).transpose()
                    }).map_err(|_| polyclave_adapters::Error::ResumeIncomplete)?;
                    if Path::new(&work.attempt.worktree_path) != work.workspace.cwd {
                        return Err(polyclave_adapters::Error::ResumeIncomplete);
                    }
                    polyclave_adapters::sync_claude_session_for_worktree(
                        &self.state,
                        &work.attempt,
                        previous.as_ref(),
                    )
                    .map_err(|_| polyclave_adapters::Error::ResumeIncomplete)?;
                }
                if work.review_only {
                    claude_reviewer(&ctx, Uuid::new_v4(), isolation)
                } else {
                    claude_worker(&ctx, Uuid::new_v4(), isolation)
                }
            }
            // The ACP bridge is this daemon's own executable, the same one that
            // supervises Workers.
            Vendor::Agy => {
                if work.review_only {
                    agy_acp_reviewer(&ctx, &self.supervisor, isolation)
                } else {
                    agy_acp_worker(&ctx, &self.supervisor, isolation)
                }
            }
            Vendor::Dsh => match (work.review_only, self.dsh_user_home.as_deref()) {
                (true, Some(home)) => {
                    polyclave_adapters::dsh_reviewer_from(&ctx, isolation, Some(home))
                }
                (true, None) => dsh_reviewer(&ctx, isolation),
                (false, Some(home)) => {
                    polyclave_adapters::dsh_worker_from(&ctx, isolation, Some(home))
                }
                (false, None) => dsh_worker(&ctx, isolation),
            },
            Vendor::Mcode => {
                if work.review_only {
                    mcode_acp_reviewer(&ctx, &self.supervisor, isolation)
                } else {
                    mcode_acp_worker(&ctx, &self.supervisor, isolation)
                }
            }
        }
    }

    pub(crate) fn release_present(&self, turn: i64) -> Result<bool> {
        match self.marker(turn).symlink_metadata() {
            Ok(m) if m.file_type().is_file() => Ok(true),
            Ok(_) => Err(Error::Invalid("invalid supervisor release evidence")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(Error::Invalid("cannot read supervisor release evidence")),
        }
    }

    fn finish(
        &self,
        turn: i64,
        work: Option<&RunWork>,
        end: EndReason,
        writer: WriterCheck,
        outcome: &Exit,
    ) -> Result<RunDto> {
        let run = self.settle_turn(
            turn,
            work,
            end,
            writer,
            outcome.code,
            outcome.detail.as_deref(),
            outcome.infrastructure,
        )?;
        self.remove_turn_files(turn)?;
        if let (Some(work), Some(run)) = (work, &run) {
            if let Some(sha) = run.result_sha.as_deref() {
                self.runs.sync_verified(&work.id, sha)?;
            }
            if run.status == RunStatus::Done {
                let sink = self.completion.lock().unwrap().clone();
                if let Some(sink) = sink {
                    sink(run.id.clone());
                }
            }
        }
        run.ok_or(Error::NotFound)
    }

    pub(crate) fn settle(
        &self,
        turn: i64,
        work: Option<&RunWork>,
        end: EndReason,
        writer: WriterCheck,
        exit: Option<i32>,
        error_detail: Option<&str>,
    ) -> Result<Option<RunDto>> {
        self.settle_turn(turn, work, end, writer, exit, error_detail, false)
    }

    /// `infrastructure` marks an exit that the vendor's transport caused. It is
    /// never settled as a missing result after the last correction.
    #[allow(clippy::too_many_arguments)]
    fn settle_turn(
        &self,
        turn: i64,
        work: Option<&RunWork>,
        end: EndReason,
        writer: WriterCheck,
        exit: Option<i32>,
        error_detail: Option<&str>,
        infrastructure: bool,
    ) -> Result<Option<RunDto>> {
        // Revoke the token before importing Git state, so an in-flight MCP
        // verification cannot create a late receipt after this snapshot.
        self.revoke(turn)?;
        let mut verdict = work
            .map(|w| self.runs.verdict(w, writer, Some(turn)))
            .transpose()?;
        if let (Some(w), Some(v)) = (work, &mut verdict) {
            if end == EndReason::Exit
                && !infrastructure
                && w.attempt.corrections >= 2
                && v.detail.as_deref() == Some(crate::classify::RETRYABLE_DETAIL)
                && self
                    .runs
                    .store
                    .read(|db| Ok(load_turn(db, turn)?.mode == TurnMode::Correction))?
            {
                v.status = RunStatus::Failed;
                v.detail = Some(match error_detail {
                    Some(detail) => format!("no accepted result after 2 corrections ({detail})"),
                    None => "no accepted result after 2 corrections".into(),
                });
            } else if v.detail.as_deref() == Some(crate::classify::RETRYABLE_DETAIL) {
                if let Some(detail) = error_detail {
                    v.detail = Some(detail.to_owned());
                }
            }
        }
        let work = work.map(|w| (w.run.id.clone(), w.attempt.id, w.attempt.attempt_no));
        self.runs.store.write(move|db|{
            let stamp=now(db)?;
            let status=match end {
                EndReason::Cancel=>TurnStatus::Cancelled,
                EndReason::Exit if exit==Some(0)=>TurnStatus::Completed,
                EndReason::Exit=>TurnStatus::Failed,
                _=>TurnStatus::Interrupted,
            };
            let updated_turns = db.execute(
                "UPDATE turns SET status=?2,end_reason=?3,writer_check=?4,exit_code=?5,ended_at=?6 WHERE id=?1 AND status='running'",
                params![turn,enum_value(status)?,enum_value(end)?,enum_value(writer)?,exit,stamp])?;
            if updated_turns == 0 {
                return work.map(|(id, _, _)| load_run(db, &id)).transpose();
            }
            change(db,ChangeTopic::Turn,&turn.to_string(),&load_turn(db,turn)?)?;
            let Some(((id,aid,n),verdict))=work.zip(verdict) else {return Ok(None);};
            let current=load_run(db,&id)?;
            if current.current_attempt!=n || matches!(current.status,RunStatus::Done|RunStatus::Failed){return Ok(Some(current));}
            let end_status=if writer==WriterCheck::Possible {"cancelled"} else if verdict.status==RunStatus::Done {"completed"} else {"interrupted"};
            db.execute("UPDATE attempts SET status=?2,ended_at=?3 WHERE id=?1",params![aid,end_status,stamp])?;
            change(db,ChangeTopic::Attempt,&aid.to_string(),&load_attempt(db,aid)?)?;
            let accepted=if verdict.status==RunStatus::Done{Some(aid)}else{None};
            let source=accepted.map(|_|"agent");
            db.execute("UPDATE runs SET status=?2,detail=?3,result_sha=?4,observed_sha=?5,accepted_attempt_id=?6,
                result_source=?7,updated_at=?8 WHERE id=?1",
                params![id,enum_value(verdict.status)?,verdict.detail,verdict.result_sha,verdict.observed_sha,accepted,source,stamp])?;
            if let Some(sha)=&verdict.result_sha{Store::record_run_memory(db,&id,&current.repo_cwd,"Host verified the result",Some(sha))?;}
            let r=load_run(db,&id)?;
            if end == EndReason::NeverStarted && writer == WriterCheck::Excluded {
                reservation::release_unstarted(db, &r)?;
            }
            crate::runs::record_settlement(db, &r)?;
            Ok(Some(r))
        })
    }

    fn revoke(&self, turn: i64) -> Result<()> {
        self.runs.store.write(move |db| {
            db.execute("UPDATE turns SET mcp_revoked=1 WHERE id=?1", [turn])?;
            Ok(())
        })
    }

    fn remove_turn_overlays(&self, turn: i64) -> Result<()> {
        remove(&tmp_config_path(&self.state, turn))?;
        remove(&tmp_dsh_patch_path(&self.state, turn))?;
        remove_dir(&tmp_worker_scratch_dir(&self.state, turn))
    }

    pub(crate) fn remove_turn_files(&self, turn: i64) -> Result<()> {
        self.remove_turn_overlays(turn)?;
        remove(&self.marker(turn))
    }
}

/// The usage telemetry of one turn whose process was released.
struct TurnTelemetry {
    observer: Arc<Mutex<TelemetryObserver>>,
    /// Disconnects when the stdout reader ends.
    reader_done: std::sync::mpsc::Receiver<()>,
    started: Instant,
    ended: Option<Instant>,
    secrets: Arc<[String]>,
}

impl TurnTelemetry {
    /// How long a stopped turn waits for output that its process had already
    /// written. A descendant can hold the pipe open for longer.
    const DRAIN: Duration = Duration::from_millis(250);

    fn finish(self, outcome: &Exit) -> RunTelemetry {
        let ended = self.ended.unwrap_or_else(Instant::now);
        let _ = self.reader_done.recv_timeout(Self::DRAIN);
        // After an unconfirmed stop the process may still be running.
        let duration = (!outcome.unconfirmed)
            .then(|| u64::try_from(ended.saturating_duration_since(self.started).as_millis()).ok())
            .flatten();
        let telemetry = match self.observer.lock() {
            Ok(observer) => observer.snapshot(duration),
            Err(poisoned) => poisoned.into_inner().snapshot(duration),
        };
        // The reader drops lines that contain a credential as plain text. JSON
        // can also spell one with escapes, which only the parsed value shows.
        let clean = serde_json::to_value(&telemetry)
            .is_ok_and(|value| !contains_secret(&value, &self.secrets));
        if clean {
            telemetry
        } else {
            RunTelemetry {
                duration_ms: telemetry.duration_ms,
                collection_error: Some(TelemetryError::SourceUnavailable),
                ..RunTelemetry::default()
            }
        }
    }
}

fn telemetry_observer(work: &RunWork) -> TelemetryObserver {
    let vendor = work.run.vendor;
    let effort = worker_effort(vendor, work.reasoning_effort);
    let context = TelemetryContext {
        run_id: Label::new(&work.run.id),
        attempt_no: Some(work.attempt.attempt_no),
        requested_model: work.run.model.as_deref().and_then(Label::new),
        requested_reasoning_effort: effort
            .and_then(|effort| enum_value(effort).ok())
            .and_then(|effort| Label::new(&effort)),
        requested_fast_mode: None,
        surface: match vendor {
            Vendor::Claude => InvocationSurface::SdkCli,
            Vendor::Agy => InvocationSurface::Agy,
            Vendor::Codex | Vendor::Dsh | Vendor::Mcode => InvocationSurface::Cli,
        },
        pre_run_quota: None,
        collected_at: unix_ms(),
        concurrent_run_ids: None,
    };
    TelemetryObserver::new(vendor, context, work.attempt.agent_thread_id.is_some())
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_millis()).ok())
        .unwrap_or_default()
}

struct Slot {
    active: Arc<Mutex<Active>>,
    idle: Arc<Condvar>,
    id: String,
    cancel: Arc<AtomicBool>,
}
impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut a) = self.active.lock() {
            a.remove(&self.id);
        }
        self.idle.notify_all();
    }
}
struct Exit {
    code: Option<i32>,
    // GO may have reached the supervisor and no successful wait followed.
    unconfirmed: bool,
    cancelled: bool,
    detail: Option<String>,
    // The vendor CLI itself reported a transport failure as the cause.
    infrastructure: bool,
    denied_tools: Vec<String>,
}
impl Exit {
    fn evidence(&self, released: bool) -> (EndReason, WriterCheck) {
        // A failed GO or wait may race a late marker. Even a platform
        // guaranteeing hard stops cannot vouch for an unconfirmed stop.
        if self.unconfirmed {
            return (EndReason::HostLost, WriterCheck::Possible);
        }
        if !released {
            return (EndReason::NeverStarted, WriterCheck::Excluded);
        }
        let end = if self.cancelled {
            EndReason::Cancel
        } else if self.code.is_some_and(|code| code >= 0) {
            return (EndReason::Exit, WriterCheck::Excluded);
        } else {
            EndReason::HostLost
        };
        let writer = if hard_stop_excludes_writers() {
            WriterCheck::Excluded
        } else {
            WriterCheck::Possible
        };
        (end, writer)
    }

    fn unconfirmed(detail: &str) -> Self {
        Self {
            unconfirmed: true,
            ..Self::error(detail)
        }
    }
    fn cancelled() -> Self {
        Self {
            code: None,
            unconfirmed: false,
            cancelled: true,
            detail: None,
            infrastructure: false,
            denied_tools: Vec::new(),
        }
    }
    fn error(detail: impl Into<String>) -> Self {
        Self {
            code: None,
            unconfirmed: false,
            cancelled: false,
            detail: Some(detail.into()),
            infrastructure: false,
            denied_tools: Vec::new(),
        }
    }
}

const MAX_REFUSED_CALLS_IN_PROMPT: usize = 8;
const MAX_REFUSED_LABEL_CHARS: usize = 96;

/// Tool-call labels the ACP bridge reported as refused in its terminal `result` event.
pub(crate) fn reported_denied_tool_calls(line: &str) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    if v.get("event")?.as_str()? != "result" {
        return None;
    }
    let arr = v.get("result")?.get("denied_tools")?.as_array()?;
    let labels: Vec<String> = arr
        .iter()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect();
    (!labels.is_empty()).then_some(labels)
}

pub(crate) fn sanitize_refused_tool_label(raw: &str, secrets: &[String]) -> String {
    let redacted = redact_complete(raw, secrets);
    let collapsed: String = redacted
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return String::new();
    }
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(MAX_REFUSED_LABEL_CHARS).collect();
    if chars.next().is_some() {
        let keep = MAX_REFUSED_LABEL_CHARS.saturating_sub(3);
        let mut out: String = prefix.chars().take(keep).collect();
        out.push_str("...");
        out
    } else {
        prefix
    }
}

pub(crate) fn correction_prompt(review_only: bool, denied_tools: &[String]) -> String {
    if !review_only {
        return "The host did not see a result. Finish the requested changes, follow the delivery steps above, and submit the exact commit.".into();
    }
    let refused = if denied_tools.is_empty() {
        String::new()
    } else {
        format!(" Refused last turn: {}.", denied_tools.join(", "))
    };
    format!(
        "The host did not see a submitted review report.{refused} A call this review refused can end your turn; do not retry a refused call, even if the instructions ask for it. Note in your report which requested steps were skipped because they were refused, then complete the review without changing files and call submit_result with run_id, branch, complete: true, and report."
    )
}

/// The error a Worker CLI reports on its JSON stdout stream: Claude's
/// `result` with `is_error`, Codex's `error` or `turn.failed` events, or
/// `dsh`'s `final` error event.
pub(crate) fn reported_worker_error(line: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let text = match v.get("type")?.as_str()? {
        "result" if v.get("is_error").and_then(|e| e.as_bool()) == Some(true) => {
            v.get("result")?.as_str()?
        }
        "error" => v.get("message")?.as_str()?,
        "turn.failed" => v.get("error")?.get("message")?.as_str()?,
        "final" if !polyclave_adapters::dsh_final_completed(&v) => {
            polyclave_adapters::dsh_final_failure_text(&v)?
        }
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
fn read_stderr_tail(stderr: impl Read, secrets: &[String]) -> Option<String> {
    format_diagnostic(&read_stderr_with_activity(stderr, secrets, || {}))
}

/// The redacted end of stderr, with its lines intact.
fn read_stderr_with_activity(
    mut stderr: impl Read,
    secrets: &[String],
    mut on_chunk: impl FnMut(),
) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut filter = Redactor::for_diagnostics();
    while let Ok(n) = stderr.read(&mut chunk) {
        if n == 0 {
            break;
        }
        on_chunk();
        buf.extend(filter.push_bytes(&chunk[..n], secrets));
        if buf.len() > 64 * 1024 {
            let excess = buf.len() - 16 * 1024;
            buf.drain(..excess);
        }
    }
    if filter.has_pending() {
        buf.extend_from_slice(b"[redacted]");
    }
    String::from_utf8_lossy(&buf).into_owned()
}

pub(crate) fn redact_stderr_tail(raw: &str, secrets: &[String]) -> Option<String> {
    format_diagnostic(&diagnostic(raw, secrets))
}

fn format_diagnostic(out: &str) -> Option<String> {
    let collapsed: String = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    const MAX_BYTES: usize = 512;
    if collapsed.len() <= MAX_BYTES {
        Some(collapsed)
    } else {
        let start = collapsed.ceil_char_boundary(collapsed.len() - (MAX_BYTES - 3));
        Some(format!("...{}", &collapsed[start..]))
    }
}

pub(crate) fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Error::Invalid("could not remove a temporary turn file")),
    }
}

pub(crate) fn remove_dir(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Error::Invalid(
            "could not remove a temporary turn directory",
        )),
    }
}

pub(crate) fn load_turn(db: &Connection, id: i64) -> Result<TurnDto> {
    db.query_row("SELECT id,session_id,run_id,attempt_id,parent_turn_id,mode,status,phase,exit_code,end_reason,writer_check,started_at,ended_at FROM turns WHERE id=?1",[id],
        |r|Ok(TurnDto{id:r.get(0)?,session_id:r.get(1)?,run_id:r.get(2)?,attempt_id:r.get(3)?,parent_turn_id:r.get(4)?,
            mode:decode_enum(&r.get::<_,String>(5)?)?,status:decode_enum(&r.get::<_,String>(6)?)?,phase:decode_enum(&r.get::<_,String>(7)?)?,
            exit_code:r.get(8)?,end_reason:r.get::<_,Option<String>>(9)?.as_deref().map(decode_enum).transpose()?,
            writer_check:r.get::<_,Option<String>>(10)?.as_deref().map(decode_enum).transpose()?,started_at:r.get(11)?,ended_at:r.get(12)?}))
       .optional()?.ok_or(Error::NotFound)
}

fn worker_effort(vendor: Vendor, effort: Option<ReasoningEffort>) -> Option<ReasoningEffort> {
    match vendor {
        // DSH has no runner-imposed default: omission must leave the user's
        // profile and the provider's native default in force. Explicit values
        // are preserved here and checked against the selected model by the
        // DSH adapter, which owns the native value domain.
        Vendor::Dsh => effort,
        _ if polyclave_adapters::vendor_capabilities(vendor).supports_reasoning_effort => {
            Some(effort.unwrap_or(ReasoningEffort::Medium))
        }
        _ => None,
    }
}

fn worker_instructions(work: &RunWork, prompt: &str) -> String {
    let delivery = if work.review_only {
        "This is a review-only Run: do not modify or commit files. You may run the repository's existing checks and read public documentation online; build output goes to $CARGO_TARGET_DIR and the temporary directory. In your report, list each check you ran with its command and result, and each check that could not run with the reason. Call submit_result with run_id, branch, complete: true, and report (including a 'VERDICT: APPROVE', 'VERDICT: APPROVE WITH NITS', or 'VERDICT: REQUEST CHANGES' line). If you cannot finish because of a conflict or a missing decision, call report_blocked with the reason instead of stopping silently.".to_owned()
    } else if crate::runs::uses_host_staging(work.run.vendor) {
        "Use the host commit_and_stage tool with a commit message and optional repository-relative paths within the Ticket scope. Then call submit_result with the SHA it returned. Pass complete: false if you stop before the requested work is finished, and list what remains in not_done. Do not commit or push with shell Git. If you cannot finish because of a conflict or a missing decision, call report_blocked with the reason instead of stopping silently.".to_owned()
    } else {
        let refspec = work.id.full_ref();
        format!(
            "Only git push polyclave-staging {refspec}:{refspec}. Commit with Run-Id: {} in every commit, then use the host submit_result tool. If you cannot finish because of a conflict or a missing decision, call report_blocked with the reason instead of stopping silently.",
            work.run.id
        )
    };
    let (port_start, port_end) =
        polyclave_adapters::dev_port_range_for_worktree(&work.workspace.cwd);
    let dev_ports = format!(
        "Dev server ports: POLYCLAVE_DEV_PORTS={port_start}-{port_end}, PORT={port_start}. Bind dev servers to 127.0.0.1 (e.g. Vite without --host), not 0.0.0.0."
    );
    format!(
        "Run: {}\nAttempt branch: {}\n{delivery}\n{dev_ports}\n\n{prompt}",
        work.run.id, work.attempt.branch
    )
}

fn usable_codex_service_tier(result: polyclave_store::Result<Option<String>>) -> Option<String> {
    match result {
        Ok(Some(tier)) if polyclave_proto::CODEX_SERVICE_TIERS.contains(&tier.as_str()) => {
            Some(tier)
        }
        Ok(Some(_)) => {
            eprintln!("warning: invalid stored codex service tier ignored");
            None
        }
        Err(_) => {
            eprintln!("warning: codex service tier could not be read; ignored");
            None
        }
        Ok(None) => None,
    }
}

#[cfg(test)]
mod free_space_tests {
    #[test]
    fn probes_real_volume_and_reports_missing_path() {
        let dir = tempfile::tempdir().unwrap();
        assert!(super::free_space(dir.path()).unwrap() > 0);
        assert!(super::free_space(&dir.path().join("missing")).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::{redact_stderr_tail, reported_worker_error};

    #[test]
    fn unconfirmed_stop_does_not_depend_on_marker_timing() {
        use super::{EndReason, Exit, WriterCheck};
        for released in [false, true] {
            assert_eq!(
                Exit::unconfirmed("wait failed").evidence(released),
                (EndReason::HostLost, WriterCheck::Possible)
            );
        }
        assert_eq!(
            Exit::cancelled().evidence(false),
            (EndReason::NeverStarted, WriterCheck::Excluded)
        );
    }

    #[test]
    fn unavailable_codex_tier_is_ignored() {
        assert_eq!(
            super::usable_codex_service_tier(Err(polyclave_store::Error::Closed)),
            None
        );
    }

    #[test]
    fn worker_reasoning_effort_defaults_to_medium_for_supported_vendors() {
        use super::{worker_effort, ReasoningEffort, Vendor};

        for vendor in [Vendor::Codex, Vendor::Claude, Vendor::Mcode] {
            assert_eq!(worker_effort(vendor, None), Some(ReasoningEffort::Medium));
            assert_eq!(
                worker_effort(vendor, Some(ReasoningEffort::Max)),
                Some(ReasoningEffort::Max)
            );
        }
        // DSH supports effort but its provider native default stays in force
        // when the caller did not ask for a level. Explicit values pass through
        // to the adapter, which rejects what the selected model cannot accept.
        assert_eq!(worker_effort(Vendor::Dsh, None), None);
        for effort in [
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Xhigh,
            ReasoningEffort::Max,
        ] {
            assert_eq!(worker_effort(Vendor::Dsh, Some(effort)), Some(effort));
        }
        assert_eq!(worker_effort(Vendor::Agy, None), None);
        assert_eq!(worker_effort(Vendor::Agy, Some(ReasoningEffort::Max)), None);
    }

    #[test]
    fn reported_worker_error_reads_cli_failures_from_stdout_json() {
        let claude = r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#;
        assert_eq!(
            reported_worker_error(claude).as_deref(),
            Some("Not logged in · Please run /login")
        );
        let ok = r#"{"type":"result","subtype":"success","is_error":false,"result":"done"}"#;
        assert_eq!(reported_worker_error(ok), None);
        let codex_err = r#"{"type":"error","message":"stream disconnected"}"#;
        assert_eq!(
            reported_worker_error(codex_err).as_deref(),
            Some("stream disconnected")
        );
        let codex_failed = r#"{"type":"turn.failed","error":{"message":"usage limit reached"}}"#;
        assert_eq!(
            reported_worker_error(codex_failed).as_deref(),
            Some("usage limit reached")
        );
        // `dsh` reports the terminal reason as an object with a `kind`.
        let dsh_final_err = r#"{"type":"final","sessionId":"s1","reason":{"kind":"error","error":{"code":"provider_timeout","message":"dsh provider timeout"}},"text":"ignored detail"}"#;
        assert_eq!(
            reported_worker_error(dsh_final_err).as_deref(),
            Some("dsh provider timeout")
        );
        let dsh_final_null =
            r#"{"type":"final","sessionId":"s1","reason":null,"text":"no terminal end"}"#;
        assert_eq!(
            reported_worker_error(dsh_final_null).as_deref(),
            Some("no terminal end")
        );
        let dsh_final_ok =
            r#"{"type":"final","sessionId":"s1","reason":{"kind":"completed"},"text":"finished"}"#;
        assert_eq!(reported_worker_error(dsh_final_ok), None);
        assert_eq!(reported_worker_error("not json"), None);
    }

    #[test]
    fn worker_instructions_include_dev_ports_and_loopback_bind() {
        use super::worker_instructions;
        use crate::mirror::{AttemptGit, RunGit};
        use crate::runs::RunWork;
        use crate::worktree::Workspace;
        use polyclave_proto::{AttemptDto, AttemptStatus, RunDto, RunStatus, Vendor};
        use std::path::PathBuf;

        let worktree = PathBuf::from("/tmp/polyclave-test/worktrees/run-1-a1");
        let (start, end) = polyclave_adapters::dev_port_range_for_worktree(&worktree);
        let work = RunWork {
            run: RunDto {
                id: "run-1".into(),
                ticket_id: "t-1".into(),
                hub_session_id: "hub-1".into(),
                worker_session_id: "w-1".into(),
                request_id: "req-1".into(),
                repo_cwd: "/tmp/polyclave-test/repo".into(),
                vendor: Vendor::Codex,
                model: None,
                instructions: "task".into(),
                context_refs_json: None,
                base_branch: "main".into(),
                base_sha: "abc123".into(),
                status: RunStatus::Running,
                current_attempt: 1,
                max_attempts: 1,
                accepted_attempt_id: None,
                detail: None,
                result_sha: None,
                observed_sha: None,
                result_source: None,
                resolution: None,
                stuck_commands: Vec::new(),
                created_at: "now".into(),
                updated_at: "now".into(),
            },
            attempt: AttemptDto {
                id: 1,
                run_id: "run-1".into(),
                attempt_no: 1,
                branch: "agent/run-1/a1".into(),
                worktree_path: worktree.to_string_lossy().into_owned(),
                agent_thread_id: None,
                corrections: 0,
                status: AttemptStatus::Running,
                created_at: "now".into(),
                ended_at: None,
            },
            id: AttemptGit {
                run: RunGit {
                    repo: PathBuf::from("/tmp/polyclave-test/repo"),
                    mirror: PathBuf::from("/tmp/polyclave-test/mirror.git"),
                    id: "run-1".into(),
                    base: "main".into(),
                },
                number: 1,
            },
            workspace: Workspace {
                cwd: worktree,
                staging: PathBuf::from("/tmp/polyclave-test/staging"),
                branch: "agent/run-1/a1".into(),
            },
            reasoning_effort: None,
            review_only: false,
        };

        let text = worker_instructions(&work, "do the task");
        assert!(
            text.contains(&format!("POLYCLAVE_DEV_PORTS={start}-{end}")),
            "missing port range in: {text}"
        );
        assert!(
            text.contains(&format!("PORT={start}")),
            "missing PORT in: {text}"
        );
        assert!(
            text.contains("127.0.0.1") && text.contains("0.0.0.0"),
            "missing loopback-bind instruction in: {text}"
        );

        let mut review_work = work;
        review_work.review_only = true;
        let review_text = worker_instructions(&review_work, "review the diff");
        assert!(review_text.contains("review-only Run"));
        assert!(review_text.contains("do not modify or commit files"));
        assert!(review_text.contains("existing checks"));
        assert!(review_text.contains("public documentation online"));
        assert!(review_text.contains("$CARGO_TARGET_DIR"));
        assert!(review_text.contains("VERDICT: APPROVE"));
        assert!(review_text.contains("submit_result"));
        assert!(review_text.contains("report_blocked"));
    }

    #[test]
    fn review_only_start_prompt_allows_existing_checks_and_keeps_delivery_rules() {
        use super::worker_instructions;
        use crate::mirror::{AttemptGit, RunGit};
        use crate::runs::RunWork;
        use crate::worktree::Workspace;
        use polyclave_proto::{AttemptDto, AttemptStatus, RunDto, RunStatus, Vendor};
        use std::path::PathBuf;

        let worktree = PathBuf::from("/tmp/polyclave-test/worktrees/run-review-a1");
        let mut work = RunWork {
            run: RunDto {
                id: "run-review".into(),
                ticket_id: "t-review".into(),
                hub_session_id: "hub-1".into(),
                worker_session_id: "w-1".into(),
                request_id: "req-review".into(),
                repo_cwd: "/tmp/polyclave-test/repo".into(),
                vendor: Vendor::Claude,
                model: None,
                instructions: "review".into(),
                context_refs_json: None,
                base_branch: "main".into(),
                base_sha: "abc123".into(),
                status: RunStatus::Running,
                current_attempt: 1,
                max_attempts: 1,
                accepted_attempt_id: None,
                detail: None,
                result_sha: None,
                observed_sha: None,
                result_source: None,
                resolution: None,
                stuck_commands: Vec::new(),
                created_at: "now".into(),
                updated_at: "now".into(),
            },
            attempt: AttemptDto {
                id: 1,
                run_id: "run-review".into(),
                attempt_no: 1,
                branch: "agent/run-review/a1".into(),
                worktree_path: worktree.to_string_lossy().into_owned(),
                agent_thread_id: None,
                corrections: 0,
                status: AttemptStatus::Running,
                created_at: "now".into(),
                ended_at: None,
            },
            id: AttemptGit {
                run: RunGit {
                    repo: PathBuf::from("/tmp/polyclave-test/repo"),
                    mirror: PathBuf::from("/tmp/polyclave-test/mirror.git"),
                    id: "run-review".into(),
                    base: "main".into(),
                },
                number: 1,
            },
            workspace: Workspace {
                cwd: worktree,
                staging: PathBuf::from("/tmp/polyclave-test/staging"),
                branch: "agent/run-review/a1".into(),
            },
            reasoning_effort: None,
            review_only: true,
        };

        let review = worker_instructions(&work, "review the changes");
        let line = review.lines().nth(2).expect("delivery line");
        assert!(line.contains("This is a review-only Run: do not modify or commit files."));
        assert!(line.contains("run the repository's existing checks"));
        assert!(line.contains("read public documentation online"));
        assert!(line.contains("$CARGO_TARGET_DIR"));
        assert!(line.contains("temporary directory"));
        assert!(line.contains("command and result"));
        assert!(line.contains("could not run with the reason"));
        assert!(line.contains("submit_result"));
        assert!(line.contains("VERDICT: APPROVE"));
        assert!(line.contains("VERDICT: APPROVE WITH NITS"));
        assert!(line.contains("VERDICT: REQUEST CHANGES"));
        assert!(line.contains("report_blocked"));
        assert!(!line.contains("commit_and_stage"));

        work.review_only = false;
        let worker = worker_instructions(&work, "implement the changes");
        let worker_line = worker.lines().nth(2).expect("worker delivery line");
        assert!(worker_line.contains("commit_and_stage"));
        assert!(!worker_line.contains("review-only Run"));
        assert!(!worker_line.contains("$CARGO_TARGET_DIR"));
    }

    struct Unconfined;

    impl polyclave_adapters::WorkerIsolation for Unconfined {
        fn verified_command(
            &self,
            worker: &std::path::Path,
            args: &[std::ffi::OsString],
            _: &[std::path::PathBuf],
        ) -> Result<(std::path::PathBuf, Vec<std::ffi::OsString>), polyclave_adapters::Error>
        {
            Ok((worker.into(), args.to_vec()))
        }
    }

    #[test]
    fn a_writable_launch_without_its_build_directory_is_refused() {
        use crate::mirror::{AttemptGit, MirrorManager, RunGit};
        use crate::runs::{RunManager, RunWork};
        use crate::worktree::Workspace;
        use polyclave_proto::{AttemptDto, AttemptStatus, RunDto, RunStatus, Vendor};

        let tmp = tempfile::tempdir().unwrap();
        let state = polyclave_os::canonical_real_path(tmp.path()).unwrap();
        let store = polyclave_store::Store::open(state.join("db")).unwrap();
        let mirror = std::sync::Arc::new(MirrorManager::new(&state).unwrap());
        let mut runner =
            super::TurnRunner::for_sweep_test(RunManager::new(store, mirror), state.clone());
        // mcode copies no login, so its setup needs no real credentials.
        let data_dir = state.join("isolated-homes/mcode");
        let cwd = state.join("worktrees/run1-a1");
        let staging = state.join("staging/run1-a1.git");
        let (repo, mirror_dir) = (state.join("repo"), state.join("mirror.git"));
        for directory in [&data_dir, &cwd, &staging, &repo, &mirror_dir] {
            std::fs::create_dir_all(directory).unwrap();
        }
        std::fs::write(data_dir.join("auth.json"), "{}").unwrap();
        runner.mcode = std::env::current_exe().unwrap();
        runner.confinement = Some(std::sync::Arc::new(Unconfined));
        let work = RunWork {
            run: RunDto {
                id: "run1".into(),
                ticket_id: "t-1".into(),
                hub_session_id: "hub-1".into(),
                worker_session_id: "w-1".into(),
                request_id: "req-1".into(),
                repo_cwd: "repo".into(),
                vendor: Vendor::Mcode,
                model: None,
                instructions: "task".into(),
                context_refs_json: None,
                base_branch: "main".into(),
                base_sha: "abc123".into(),
                status: RunStatus::Running,
                current_attempt: 1,
                max_attempts: 1,
                accepted_attempt_id: None,
                detail: None,
                result_sha: None,
                observed_sha: None,
                result_source: None,
                resolution: None,
                stuck_commands: Vec::new(),
                created_at: "now".into(),
                updated_at: "now".into(),
            },
            attempt: AttemptDto {
                id: 1,
                run_id: "run1".into(),
                attempt_no: 1,
                branch: "agent/run1/a1".into(),
                worktree_path: cwd.to_string_lossy().into_owned(),
                agent_thread_id: None,
                corrections: 0,
                status: AttemptStatus::Running,
                created_at: "now".into(),
                ended_at: None,
            },
            id: AttemptGit {
                run: RunGit {
                    repo,
                    mirror: mirror_dir,
                    id: "run1".into(),
                    base: "main".into(),
                },
                number: 1,
            },
            workspace: Workspace {
                cwd: cwd.clone(),
                staging,
                branch: "agent/run1/a1".into(),
            },
            reasoning_effort: None,
            review_only: false,
        };

        // The host prepared the directory and it vanished before the command.
        assert!(matches!(
            runner.command(&work, 1, "token"),
            Err(polyclave_adapters::Error::BuildDirectoryMissing)
        ));

        std::fs::create_dir_all(polyclave_adapters::attempt_build_target(&state, &cwd).unwrap())
            .unwrap();
        assert!(runner.command(&work, 2, "token").is_ok());
    }

    #[test]
    fn r31_stderr_is_sanitized_before_rolling_the_capture_buffer() {
        let raw = format!("warning Bearer {}; diagnostic", "x".repeat(75_000));
        assert_eq!(
            super::read_stderr_tail(raw.as_bytes(), &[]).as_deref(),
            Some("warning Bearer [redacted]; diagnostic")
        );
    }

    #[test]
    fn redact_stderr_tail_strips_secrets_bearer_tokens_and_bounds_length() {
        let secrets = vec!["turn-secret-123".to_owned(), "sk-ant-secret".to_owned()];
        let raw = "line1 Authorization: Bearer my-jwt-token\nline2 token=turn-secret-123\nkey=sk-ant-secret";
        let tail = redact_stderr_tail(raw, &secrets).unwrap();
        assert!(!tail.contains("my-jwt-token"));
        assert!(!tail.contains("turn-secret-123"));
        assert!(!tail.contains("sk-ant-secret"));
        assert!(tail.contains("Bearer [redacted]"));
        assert!(tail.contains("[redacted]"));

        let long = format!("prefix {} suffix", "x".repeat(700));
        let bounded = redact_stderr_tail(&long, &[]).unwrap();
        assert!(bounded.len() <= 512);
        assert!(bounded.starts_with("..."));
        assert!(bounded.ends_with("suffix"));
        assert_eq!(redact_stderr_tail("   \n\t  ", &[]), None);
    }

    #[test]
    fn review_only_correction_prompt_warns_not_to_retry_and_worker_is_unchanged() {
        use super::{correction_prompt, reported_denied_tool_calls, sanitize_refused_tool_label};

        let worker_expected = "The host did not see a result. Finish the requested changes, follow the delivery steps above, and submit the exact commit.";
        assert_eq!(correction_prompt(false, &[]), worker_expected);
        assert_eq!(
            correction_prompt(false, &["edit_file (edit)".to_owned()]),
            worker_expected
        );

        let generic_expected = "The host did not see a submitted review report. A call this review refused can end your turn; do not retry a refused call, even if the instructions ask for it. Note in your report which requested steps were skipped because they were refused, then complete the review without changing files and call submit_result with run_id, branch, complete: true, and report.";
        let generic = correction_prompt(true, &[]);
        assert_eq!(generic, generic_expected);
        assert!(!generic.contains("Refused last turn:"));
        assert!(!generic.contains("only read and search"));
        assert!(!generic.contains("shell command"));
        assert!(!generic.contains("network"));

        let denied = vec![
            "edit_file (edit)".to_owned(),
            "run_shell (execute)".to_owned(),
        ];
        let named_expected = "The host did not see a submitted review report. Refused last turn: edit_file (edit), run_shell (execute). A call this review refused can end your turn; do not retry a refused call, even if the instructions ask for it. Note in your report which requested steps were skipped because they were refused, then complete the review without changing files and call submit_result with run_id, branch, complete: true, and report.";
        let named = correction_prompt(true, &denied);
        assert_eq!(named, named_expected);

        let line = r#"{"event":"result","result":{"status":"ERROR","error":"agy stopped: cancelled","denied_tools":["edit_file (edit)"]}}"#;
        assert_eq!(
            reported_denied_tool_calls(line),
            Some(vec!["edit_file (edit)".to_owned()])
        );
        assert_eq!(
            reported_denied_tool_calls(r#"{"event":"text","text":"hi"}"#),
            None
        );

        let secrets = vec!["turn-secret-999".to_owned()];
        let dirty = "edit Bearer jwt-xyz\ntoken=turn-secret-999\t(edit)";
        let clean = sanitize_refused_tool_label(dirty, &secrets);
        assert!(!clean.contains("jwt-xyz"));
        assert!(!clean.contains("turn-secret-999"));
        assert!(!clean.contains('\n'));
        assert!(clean.contains("Bearer [redacted]"));
        assert!(clean.contains("[redacted]"));

        let long = "x".repeat(200);
        let bounded = sanitize_refused_tool_label(&long, &[]);
        assert!(bounded.chars().count() <= super::MAX_REFUSED_LABEL_CHARS);
        assert!(bounded.ends_with("..."));
    }
}
