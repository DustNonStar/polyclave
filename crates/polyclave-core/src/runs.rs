pub(crate) mod disk;
pub(crate) mod reclaim;
pub(crate) mod reservation;

pub use disk::{DiskLimit, DiskUsage};
pub use reclaim::Kept;

use crate::{
    classify::{classify_review_run, classify_run, BranchCheck, ReviewReceipt, Verdict},
    mirror::{AttemptGit, MirrorManager, RunGit},
    worktree::Workspace,
};
use polyclave_adapters::mcp::{AttemptScope, HostTools};
use polyclave_os::canonical_real_path;
use polyclave_proto::{
    AttemptDto, ChangeTopic, ReasoningEffort, ResultSource, RunDto, RunEvidenceDto, RunStatus,
    TestStatus, TurnMode, Vendor, WriterCheck,
};
use polyclave_store::{
    decode_enum, enum_value, insert_run_origin_snapshot, new_id, now, parse_json, reserve_ticket,
    Error, Store,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

pub type Result<T> = std::result::Result<T, Error>;

pub const DAEMON_SHUTDOWN: &str = "Daemon is shutting down";

/// Default maximum number of local Runs (`pending` or `running`) allowed at once.
pub const DEFAULT_LOCAL_RUN_CAP: u32 = 3;
/// Highest local Run concurrency cap an owner may configure.
pub const MAX_LOCAL_RUN_CAP: u32 = 16;
const LOCAL_RUN_CAP_ERROR_PREFIX: &str = "local run concurrency cap of ";

/// Returns `true` if `error` is a local Run concurrency cap refusal.
pub fn is_local_run_cap_error(error: &Error) -> bool {
    matches!(error, Error::Refused(msg) if msg.starts_with(LOCAL_RUN_CAP_ERROR_PREFIX))
}

fn ensure_local_run_settings_table(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS local_run_settings(
            id INTEGER PRIMARY KEY CHECK (id = 1),
            max_concurrent_runs INTEGER NOT NULL CHECK (max_concurrent_runs BETWEEN 1 AND 16),
            updated_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

fn read_local_run_cap(db: &Connection) -> Result<u32> {
    let has_table: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='local_run_settings')",
        [],
        |r| r.get(0),
    )?;
    if !has_table {
        return Ok(DEFAULT_LOCAL_RUN_CAP);
    }
    let cap = db
        .query_row(
            "SELECT max_concurrent_runs FROM local_run_settings WHERE id=1",
            [],
            |r| r.get::<_, u32>(0),
        )
        .optional()?;
    Ok(cap.unwrap_or(DEFAULT_LOCAL_RUN_CAP))
}

fn count_active_local_runs(db: &Connection) -> Result<u32> {
    Ok(db.query_row(
        "SELECT COUNT(*) FROM runs r
         WHERE r.status IN ('pending', 'running')
           AND NOT EXISTS (SELECT 1 FROM mesh_admissions a WHERE a.run_id = r.id)",
        [],
        |r| r.get(0),
    )?)
}

fn check_local_run_cap(db: &Connection) -> Result<()> {
    let cap = read_local_run_cap(db)?;
    let active = count_active_local_runs(db)?;
    if active >= cap {
        return Err(Error::Refused(format!(
            "{LOCAL_RUN_CAP_ERROR_PREFIX}{cap} Runs reached ({active} active)"
        )));
    }
    Ok(())
}

/// Revalidate the scheduling snapshot in the same writer transaction that
/// changes occupancy. A pending start and a continuation already own a slot,
/// even if the cap was lowered since admission.
fn check_activation(db: &Connection, expected: &RunDto) -> Result<()> {
    let current = load_run(db, &expected.id)?;
    if &current != expected {
        return Err(Error::ConflictError);
    }
    // Work in flight may continue past a stage hold. Everything else is a new
    // start, including a Run admitted before the hold but not launched yet.
    if current.status == RunStatus::Running {
        return Ok(());
    }
    Store::check_stage_activation(db, &current.id)?;
    if current.status == RunStatus::Pending {
        return Ok(());
    }
    let node: Option<String> = db
        .query_row(
            "SELECT node_id FROM mesh_admissions WHERE run_id=?1",
            [&current.id],
            |r| r.get(0),
        )
        .optional()?;
    match node {
        Some(node) => polyclave_store::mesh_limits::check_mesh_capacity(db, &node),
        None => check_local_run_cap(db),
    }?;
    reservation::reacquire(db, &current)
}

fn blocked_reason(db: &Connection, attempt: i64, turn: Option<i64>) -> Result<Option<String>> {
    Ok(db.query_row(
        "SELECT json_extract(payload_json,'$.reason') FROM results WHERE attempt_id=?1 AND error='blocked' AND (?2 IS NULL OR turn_id=?2) ORDER BY id DESC LIMIT 1",
        params![attempt, turn], |r| r.get(0),
    ).optional()?)
}

/// An extra condition on admitting a new Run, such as a per-node cap. It never
/// replaces the local Run cap or the stage checks.
pub trait AdmissionGuard: Send + Sync + 'static {
    /// Read-only early refusal, before any mirror work is done.
    fn check(&self, db: &Connection) -> Result<()>;
    /// Runs inside the admission transaction after the Run row is written.
    /// An error rolls the whole admission back.
    fn admitted(&self, db: &Connection, run_id: &str) -> Result<()>;
}

/// What one pass did with the whole-directory receipts. `eligible` counts the
/// directories that should be gone after this pass, `bytes` what it freed, and
/// `kept` the other receipts by reason.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildDirSweep {
    pub eligible: usize,
    pub removed: usize,
    /// Of `removed`, those of which only the receipt was left.
    pub gone: usize,
    pub bytes: u64,
    pub kept: std::collections::BTreeMap<&'static str, usize>,
}

impl BuildDirSweep {
    fn keep(&mut self, reason: &'static str) {
        *self.kept.entry(reason).or_default() += 1;
    }

    /// Whether a busy gate left work over and nothing eligible failed. A pass
    /// with a failure is not partial, so that the failure is counted.
    pub(crate) fn only_interrupted(&self) -> bool {
        self.kept.contains_key("busy") && self.eligible == self.removed
    }
}

/// What the exact-content pass left, skipped or found without content.
#[derive(Default)]
pub(crate) struct CacheTally {
    /// Caches that should be gone and stayed.
    pub(crate) retained: usize,
    /// Of the removed count, those that held no file.
    pub(crate) empty: usize,
    /// A busy scheduling gate made the pass skip something.
    pub(crate) busy: bool,
}

/// `(sha, tests, tests_status, not_done)` as `submit_result` stored them.
type ReceiptRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

#[derive(Clone)]
pub struct RunManager {
    pub store: Store,
    pub git: Arc<MirrorManager>,
    cache_dir: PathBuf,
    gate: Arc<Mutex<()>>,
    closing: Arc<AtomicBool>,
    /// The unmarked worktrees that were logged last.
    unmarked_logged: Arc<Mutex<Vec<String>>>,
    /// One pass at a time deletes claimed build directories.
    sweeping: Arc<Mutex<()>>,
}

enum AdmissionPath {
    Standard,
    LocalWorker,
    HubTask,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRequest {
    pub hub_session_id: String,
    pub request_id: String,
    pub vendor: Vendor,
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<ReasoningEffort>,
    pub repo_cwd: PathBuf,
    pub instructions: String,
    pub base_branch: String,
    pub ticket_id: Option<String>,
    #[serde(default)]
    pub review_only: bool,
}

pub const REVIEW_ONLY_FLAG_REQUIRED: &str = "instructions say review only; pass review_only=true";

/// Returns `true` when task instructions begin with a "Review only" directive.
pub fn instructions_begin_with_review_only(instructions: &str) -> bool {
    let lower = instructions.trim_start().to_ascii_lowercase();
    lower.starts_with("review only") || lower.starts_with("review-only")
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Accept,
    Fail,
    AllowRetry,
    ConfirmFailed,
}

/// Audit identity only, never an authorization or a claim of human approval.
pub enum ResolutionActor {
    LocalClient,
    Device(String),
    Unknown,
}

#[derive(Clone)]
pub struct RunWork {
    pub run: RunDto,
    pub attempt: AttemptDto,
    pub id: AttemptGit,
    pub workspace: Workspace,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub review_only: bool,
}

pub fn read_min_free_bytes(store: &Store) -> Result<u64> {
    store.read(|db| {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='local_run_disk_settings')",
            [],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(crate::runner::DEFAULT_MIN_FREE_BYTES);
        }
        Ok(db
            .query_row(
                "SELECT min_free_bytes FROM local_run_disk_settings WHERE id=1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(crate::runner::DEFAULT_MIN_FREE_BYTES))
    })
}

pub fn write_min_free_bytes(store: &Store, bytes: u64) -> Result<()> {
    let bytes =
        i64::try_from(bytes).map_err(|_| Error::Invalid("free-space threshold is too large"))?;
    store.write(move |db| {
        db.execute_batch("CREATE TABLE IF NOT EXISTS local_run_disk_settings (id INTEGER PRIMARY KEY CHECK(id=1), min_free_bytes INTEGER NOT NULL CHECK(min_free_bytes>=0))")?;
        db.execute("INSERT INTO local_run_disk_settings(id,min_free_bytes) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET min_free_bytes=excluded.min_free_bytes", [bytes])?;
        Ok(())
    })
}

impl RunManager {
    /// Serialize deletion and its filesystem cleanup with Run admission and retry.
    pub fn with_project_delete<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _gate = self.gate.lock().map_err(|_| Error::Closed)?;
        f()
    }
    /// State-volume dispatch threshold, persisted alongside local Run settings.
    pub fn min_free_bytes(&self) -> Result<u64> {
        read_min_free_bytes(&self.store)
    }

    pub fn set_min_free_bytes(&self, bytes: u64) -> Result<()> {
        write_min_free_bytes(&self.store, bytes)
    }

    pub(crate) fn sweep_build_caches_excluding(
        &self,
        active: &[String],
        jobs: &Mutex<crate::runner::Active>,
        tally: &mut CacheTally,
    ) -> Result<(usize, u64)> {
        let now = std::time::SystemTime::now();
        self.sweep_exact_caches(now, active, Some(jobs), || {}, tally)
    }

    #[cfg(test)]
    fn sweep_build_caches_at(
        &self,
        now: std::time::SystemTime,
        active: &[String],
    ) -> Result<(usize, u64)> {
        self.sweep_build_caches_with_hook(now, active, None, || {})
    }

    #[cfg(test)]
    fn sweep_build_caches_with_hook(
        &self,
        now: std::time::SystemTime,
        active: &[String],
        jobs: Option<&Mutex<crate::runner::Active>>,
        after_rename: impl Fn(),
    ) -> Result<(usize, u64)> {
        self.sweep_exact_caches(now, active, jobs, after_rename, &mut Default::default())
    }

    fn sweep_exact_caches(
        &self,
        now: std::time::SystemTime,
        active: &[String],
        jobs: Option<&Mutex<crate::runner::Active>>,
        after_rename: impl Fn(),
        tally: &mut CacheTally,
    ) -> Result<(usize, u64)> {
        let active: std::collections::HashSet<_> = active.iter().collect();
        let timestamp = now
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Invalid("invalid sweep time"))?
            .as_secs();
        let candidates: Vec<(String, u32, String)> = self.store.read(|db| {
            let mut stmt = db.prepare("SELECT r.id,a.attempt_no,a.worktree_path FROM runs r JOIN attempts a ON a.run_id=r.id")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })?;
        let parent = self.git.root.join("worktrees");
        if !std::fs::symlink_metadata(&parent).is_ok_and(|m| m.file_type().is_dir()) {
            return Err(Error::Invalid("invalid worktree directory"));
        }
        let mut count = 0;
        let mut bytes = 0u64;
        for (id, number, stored) in candidates {
            if !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
                continue;
            }
            let path = parent.join(format!("{id}-a{number}"));
            let stored = Path::new(&stored);
            // `canonical_real_path` strips Windows' verbatim prefix; `std::fs::canonicalize`
            // adds it, so comparing one with the other never matched and every worktree was
            // skipped on Windows. Both sides go through the same helper.
            let parent_real = canonical_real_path(&parent).ok();
            if stored.file_name() != path.file_name()
                || stored.parent().and_then(|p| canonical_real_path(p).ok()) != parent_real
                || !std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir())
            {
                continue;
            }
            // Ignore unregistered conventional names, including legacy
            // .polyclave-swept-* paths. A registered owner must also be idle.
            let mut claimed = Vec::new();
            if !active.contains(&id) {
                let jobs = jobs
                    .map(|jobs| jobs.lock().map_err(|_| Error::Closed))
                    .transpose()?;
                // Never wait on a slow Git preparation while holding active.
                let Ok(_guard) = self.gate.try_lock() else {
                    tally.busy = true;
                    continue;
                };
                if jobs.as_ref().is_some_and(|m| m.contains_key(&id)) {
                    continue;
                }
                let eligible: bool = self.store.read(|db| {
                    Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM runs r JOIN attempts a ON a.run_id=r.id
                       WHERE r.id=?1 AND a.attempt_no=?2 AND a.worktree_path=?3
                         AND r.status IN ('done','failed') AND a.status NOT IN ('running','prepared')
                         AND julianday(r.updated_at)<julianday(?4,'unixepoch','-24 hours')
                         AND NOT EXISTS (SELECT 1 FROM attempts a2 WHERE a2.run_id=r.id AND a2.status IN ('running','prepared'))
                         AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.run_id=r.id AND (t.status='running' OR t.writer_check='possible')))",
                    params![id, number, path_text(stored)?,timestamp as i64], |r| r.get(0))?)
                })?;
                if eligible {
                    for name in ["target", "node_modules", "dist"] {
                        match crate::worktree::SweptCache::try_claim(
                            &self.git.root,
                            &path,
                            &path.join(name),
                        ) {
                            Ok(cache) => claimed.extend(cache),
                            Err(e) => {
                                tally.retained += 1;
                                eprintln!("build cache retained: {e}");
                            }
                        }
                    }
                }
            }
            after_rename();
            let (mut removed, mut held_files) = (false, false);
            for cache in claimed {
                let empty = cache.holds_no_file();
                match cache.remove() {
                    Ok(freed) => {
                        bytes = bytes.saturating_add(freed);
                        removed = true;
                        held_files |= !empty;
                    }
                    Err(e) => {
                        tally.retained += 1;
                        eprintln!("build cache retained: {e}");
                    }
                }
            }
            count += usize::from(removed);
            tally.empty += usize::from(removed && !held_files);
        }
        let cargo_root = crate::worktree::shared_cargo_target_root(&self.cache_dir);
        if std::fs::symlink_metadata(&cargo_root).is_ok_and(|m| m.file_type().is_dir()) {
            let mut claimed = Vec::new();
            {
                let jobs = jobs
                    .map(|jobs| jobs.lock().map_err(|_| Error::Closed))
                    .transpose()?;
                let Ok(_guard) = self.gate.try_lock() else {
                    tally.busy = true;
                    return Ok((count, bytes));
                };
                let mut active_set = active;
                if let Some(jobs) = &jobs {
                    active_set.extend(jobs.keys());
                }
                let (protected, known) =
                    self.cargo_target_key_sets(&active_set, timestamp as i64)?;
                // No directory enumeration or age-only fallback for unknown owners.
                for (name, repo) in known {
                    if !protected.contains(&name) {
                        match crate::worktree::SweptCache::try_claim(
                            &self.git.root,
                            &repo,
                            &cargo_root.join(name),
                        ) {
                            Ok(cache) => claimed.extend(cache),
                            Err(e) => {
                                tally.retained += 1;
                                eprintln!("shared cargo cache retained: {e}");
                            }
                        }
                    }
                }
            }
            after_rename();
            for cache in claimed {
                let empty = cache.holds_no_file();
                match cache.remove() {
                    Ok(freed) => {
                        bytes = bytes.saturating_add(freed);
                        count += 1;
                        tally.empty += usize::from(empty);
                    }
                    Err(e) => {
                        tally.retained += 1;
                        eprintln!("shared cargo cache retained: {e}");
                    }
                }
            }
        }
        Ok((count, bytes))
    }

    /// Removes the build directories of Attempts finished for 24 hours.
    ///
    /// A claim holds the activity lock and the scheduling gate. Every launch
    /// takes its Run's reservation under the activity lock first, so it either
    /// keeps the directory or finds it already moved away.
    pub(crate) fn sweep_attempt_builds(
        &self,
        now: std::time::SystemTime,
        boot: &str,
        jobs: Option<&Mutex<crate::runner::Active>>,
        after_claim: impl Fn(),
    ) -> Result<BuildDirSweep> {
        use crate::worktree::BuildReceipt;
        let io = |_| Error::Invalid("cannot read the cache registry");
        let _one = self.sweeping.lock().unwrap_or_else(|e| e.into_inner());
        let mut sweep = BuildDirSweep::default();
        let (receipts, invalid) = BuildReceipt::registered(&self.git.root).map_err(io)?;
        for _ in 0..invalid {
            sweep.keep("invalid_receipt");
        }
        // Claims of this pass whose directory holds no file.
        let mut empty = std::collections::HashSet::new();
        for receipt in receipts {
            let jobs = jobs
                .map(|jobs| jobs.lock().map_err(|_| Error::Closed))
                .transpose()?;
            if jobs
                .as_ref()
                .is_some_and(|m| m.contains_key(receipt.run_id()))
            {
                sweep.keep("live");
                continue;
            }
            // Never wait on a slow Git preparation while holding active.
            let Ok(_guard) = self.gate.try_lock() else {
                sweep.keep("busy");
                continue;
            };
            match receipt.retire_if_gone() {
                Ok(false) => {}
                Ok(true) => continue,
                Err(e) => {
                    eprintln!("build directory retained: {e}");
                    // For example a claim that stopped between its two renames.
                    sweep.eligible += 1;
                    sweep.keep("unreadable");
                    continue;
                }
            }
            if let Some(reason) = self.build_dir_in_use(&receipt, now, boot, false)? {
                sweep.keep(reason);
                continue;
            }
            match receipt.claim() {
                Ok(claim) => empty.extend(claim),
                Err(reason) => {
                    sweep.eligible += usize::from(matches!(reason, "claim_failed" | "unreadable"));
                    sweep.keep(reason);
                }
            }
        }
        after_claim();
        // This pass's claims and any an earlier one did not finish.
        let (claims, invalid) = BuildReceipt::claimed(&self.git.root).map_err(io)?;
        for _ in 0..invalid {
            sweep.keep("invalid_receipt");
        }
        for claim in claims {
            let gone = claim.only_receipt_left();
            let mut freed = 0;
            match claim.remove(&mut freed) {
                // Nothing was built, so this was not work that frees space.
                // Its directory blocks are not an effect either.
                Ok(()) if empty.contains(claim.record()) => sweep.keep("empty"),
                Ok(()) => {
                    sweep.eligible += 1;
                    sweep.removed += 1;
                    sweep.gone += usize::from(gone);
                    sweep.bytes = sweep.bytes.saturating_add(freed);
                }
                Err(e) => {
                    eprintln!("build directory retained: {e}");
                    sweep.eligible += 1;
                    sweep.bytes = sweep.bytes.saturating_add(freed);
                    sweep.keep("removal_failed");
                }
            }
        }
        Ok(sweep)
    }

    /// Why a registered build directory may still be needed, if it may.
    fn build_dir_in_use(
        &self,
        receipt: &crate::worktree::BuildReceipt,
        now: std::time::SystemTime,
        boot: &str,
        early: bool,
    ) -> Result<Option<&'static str>> {
        let timestamp = now
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Invalid("invalid sweep time"))?
            .as_secs() as i64;
        let (id, number) = (receipt.run_id(), receipt.attempt_no());
        let (known, finished): (bool, bool) = self.store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1),
                        EXISTS(SELECT 1 FROM runs r JOIN attempts a ON a.run_id=r.id
                   WHERE r.id=?1 AND a.attempt_no=?2
                     AND r.status IN ('done','failed')
                     AND (?4 OR julianday(r.updated_at)<julianday(?3,'unixepoch','-24 hours'))
                     AND NOT EXISTS (SELECT 1 FROM attempts a2 WHERE a2.run_id=r.id AND a2.status IN ('running','prepared'))
                     AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.run_id=r.id AND (t.status='running' OR t.writer_check='possible')))",
                params![id, number, timestamp, early],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })?;
        if known {
            return Ok((!finished).then_some("in_use_or_recent"));
        }
        // The project was deleted, and its turns and process identities with
        // it. As for an unknown stop without an identity, only another boot
        // proves that no process is left.
        let other_boot =
            !boot.is_empty() && !receipt.boot_epoch().is_empty() && receipt.boot_epoch() != boot;
        let old = receipt.registered_at().is_ok_and(|at| {
            now.duration_since(at)
                .is_ok_and(|age| age > std::time::Duration::from_secs(24 * 3600))
        });
        Ok((!(other_boot && old)).then_some("run_missing_unproven"))
    }

    fn cargo_target_key_sets(
        &self,
        active_run_ids: &std::collections::HashSet<&String>,
        timestamp: i64,
    ) -> Result<(
        std::collections::HashSet<String>,
        std::collections::HashMap<String, PathBuf>,
    )> {
        let active_ids: Vec<String> = active_run_ids.iter().map(|s| (*s).clone()).collect();
        let (protected_repos, known_repos): (Vec<String>, Vec<String>) = self.store.read(|db| {
            let mut protected = Vec::new();
            let mut stmt = db.prepare(
                "SELECT DISTINCT r.repo_cwd FROM runs r
                 WHERE r.status IN ('pending', 'running','interrupted','needs_review')
                    OR EXISTS(SELECT 1 FROM turns t WHERE t.run_id=r.id AND (t.status='running' OR t.writer_check='possible'))
                    OR julianday(r.updated_at) IS NULL OR julianday(r.updated_at) >= julianday(?1, 'unixepoch', '-24 hours')
                    OR EXISTS (SELECT 1 FROM attempts a WHERE a.run_id=r.id AND a.status IN ('running','prepared'))",
            )?;
            for row in stmt.query_map([timestamp], |r| r.get::<_, String>(0))? {
                protected.push(row?);
            }
            let has_gates: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='pr_gates')",
                [],
                |r| r.get(0),
            )?;
            if has_gates {
                let mut g_stmt = db.prepare(
                    "SELECT DISTINCT r.repo_cwd FROM pr_gates g
                     JOIN runs r ON r.id = g.run_id
                     WHERE (g.kind = 'job_branch'
                            AND g.status IN ('pending', 'scope_violation', 'reviewing', 'revise_requested', 'awaiting_checks'))
                        OR julianday(g.updated_at) >= julianday(?1, 'unixepoch', '-24 hours')",
                )?;
                for row in g_stmt.query_map([timestamp], |r| r.get::<_, String>(0))? {
                    protected.push(row?);
                }
            }
            for id in active_ids {
                if let Some(repo) = db
                    .query_row("SELECT repo_cwd FROM runs WHERE id=?1", [&id], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?
                {
                    protected.push(repo);
                }
            }
            let mut all_stmt = db.prepare("SELECT DISTINCT repo_cwd FROM runs")?;
            let known = all_stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((protected, known))
        })?;
        let key_for = |repo: &str| {
            crate::worktree::shared_cargo_target_dir(&self.cache_dir, Path::new(repo))
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        };
        let protected_keys = protected_repos
            .into_iter()
            .filter_map(|r| key_for(&r))
            .collect();
        let known_keys = known_repos
            .into_iter()
            .filter_map(|r| key_for(&r).map(|key| (key, PathBuf::from(r))))
            .collect();
        Ok((protected_keys, known_keys))
    }

    pub fn new(store: Store, git: Arc<MirrorManager>) -> Self {
        let cache_dir = crate::worktree::default_cache_dir_for_state(&git.root);
        let closing = Arc::new(AtomicBool::new(false));
        git.register_shutdown_flag(Arc::downgrade(&closing));
        Self {
            store,
            git,
            cache_dir,
            gate: Arc::new(Mutex::new(())),
            closing,
            unmarked_logged: Arc::default(),
            sweeping: Arc::default(),
        }
    }

    /// A one-way fence shared by REST, Mesh, the Hub and gate revisions. It
    /// must not queue behind a repository operation holding the admission gate.
    pub fn close_admission(&self) {
        self.closing.store(true, Ordering::Release);
    }

    pub(crate) fn ensure_accepting(&self) -> Result<()> {
        if self.closing.load(Ordering::Acquire) {
            Err(Error::Refused(DAEMON_SHUTDOWN.into()))
        } else {
            Ok(())
        }
    }

    pub fn with_cache_dir(mut self, cache_dir: PathBuf) -> Self {
        self.cache_dir = cache_dir;
        self
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn shared_cargo_target_dir(&self, project_root: &Path) -> PathBuf {
        let target = crate::worktree::shared_cargo_target_dir(&self.cache_dir, project_root);
        // Register only newly created, empty host targets. Never adopt a
        // pre-existing tree or infer the provenance of later build output.
        crate::worktree::prepare_shared_cache(
            &self.git.root,
            &self.cache_dir,
            project_root,
            &target,
        );
        target
    }
    pub fn get(&self, id: &str) -> Result<RunDto> {
        self.store.read(|db| load_run(db, id))
    }
    pub fn list(&self) -> Result<Vec<RunDto>> {
        self.store.read(|db| {
            let mut s = db.prepare(&format!(
                "SELECT {RUN_COLUMNS} FROM runs ORDER BY created_at,id"
            ))?;
            let mut rows = s
                .query_map([], row_run)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for run in &mut rows {
                run.stuck_commands = polyclave_store::stuck_commands_for_run(db, &run.id)?;
            }
            Ok(rows)
        })
    }

    /// Effective local Run concurrency cap (`DEFAULT_LOCAL_RUN_CAP` when unconfigured).
    pub fn local_run_cap(&self) -> Result<u32> {
        self.store.read(read_local_run_cap)
    }

    /// Number of local Runs currently `pending` or `running` (excludes mesh Runs).
    pub fn active_local_runs(&self) -> Result<u32> {
        self.store.read(count_active_local_runs)
    }

    /// Persists the local Run concurrency cap (`1..=MAX_LOCAL_RUN_CAP`).
    pub fn set_local_run_cap(&self, cap: u32) -> Result<u32> {
        if !(1..=MAX_LOCAL_RUN_CAP).contains(&cap) {
            return Err(Error::InvalidDetail(format!(
                "max_concurrent_runs must be between 1 and {MAX_LOCAL_RUN_CAP}"
            )));
        }
        self.store.write(move |db| {
            ensure_local_run_settings_table(db)?;
            let stamp = now(db)?;
            db.execute(
                "INSERT INTO local_run_settings(id, max_concurrent_runs, updated_at)
                 VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET max_concurrent_runs=excluded.max_concurrent_runs,
                    updated_at=excluded.updated_at",
                params![cap, stamp],
            )?;
            Ok(cap)
        })
    }

    pub fn dispatch_warnings(&self, run: &RunDto) -> Vec<String> {
        let allowed = |id: &str| -> Vec<String> {
            self.store
                .hub_ticket_mandate(id)
                .ok()
                .and_then(|(_, value)| value.get("allowed_paths").cloned())
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default()
        };
        let rules = allowed(&run.ticket_id);
        let mut warnings = Vec::new();
        let violations = crate::scope::extract_out_of_scope_instruction_paths(
            Path::new(&run.repo_cwd),
            &run.instructions,
            &rules,
        );
        if !violations.is_empty() {
            warnings.push(format!(
                "instructions mention path(s) outside ticket allowed_paths: {}",
                violations.join(", ")
            ));
        }
        for other in self.list().unwrap_or_default().into_iter().filter(|other| {
            other.id != run.id
                && other.repo_cwd == run.repo_cwd
                && matches!(
                    other.status,
                    RunStatus::Pending
                        | RunStatus::Running
                        | RunStatus::NeedsReview
                        | RunStatus::Interrupted
                )
        }) {
            let touched = other
                .result_sha
                .as_deref()
                .or(other.observed_sha.as_deref())
                .and_then(|sha| {
                    crate::scope::read_touched_paths(
                        &self.git.mirror_path(Path::new(&other.repo_cwd)),
                        &other.base_sha,
                        sha,
                    )
                    .ok()
                })
                .unwrap_or_default();
            let overlapping: Vec<_> = touched
                .into_iter()
                .filter(|file| {
                    rules.is_empty()
                        || rules
                            .iter()
                            .any(|rule| crate::scope::matches_touched_rule(file, rule))
                })
                .collect();
            let status = serde_json::to_value(other.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            if !overlapping.is_empty() {
                warnings.push(format!(
                    "overlaps active run {} ({}) on touched file(s): {}",
                    other.id,
                    status,
                    overlapping.join(", ")
                ));
            } else {
                let other_rules = allowed(&other.ticket_id);
                let overlapping: Vec<_> = rules
                    .iter()
                    .filter(|a| {
                        other_rules
                            .iter()
                            .any(|b| crate::scope::rules_overlap(a, b))
                    })
                    .cloned()
                    .collect();
                if !overlapping.is_empty() {
                    warnings.push(format!(
                        "overlaps active run {} ({}) on ticket path scope: {}",
                        other.id,
                        status,
                        overlapping.join(", ")
                    ));
                }
            }
        }
        warnings
    }

    /// Returns the original Run when a client repeats the same admission key.
    pub fn accept(&self, request: RunRequest) -> Result<(RunDto, bool)> {
        self.accept_guarded(request, None)
    }

    /// Like [`RunManager::accept`], with an extra admission check. A repeated
    /// admission key returns the original Run before the guard is consulted.
    /// For a new Run the guard is checked before the mirror baseline is made
    /// and again inside the transaction that writes the Run, under the same
    /// admission gate, so two concurrent admissions cannot both pass it.
    pub fn accept_guarded(
        &self,
        request: RunRequest,
        guard: Option<Arc<dyn AdmissionGuard>>,
    ) -> Result<(RunDto, bool)> {
        self.accept_inner(request, guard, AdmissionPath::Standard, None)
    }

    /// Admission for the local direct-dispatch endpoint.
    pub fn accept_local_worker(&self, request: RunRequest) -> Result<(RunDto, bool)> {
        self.accept_inner(request, None, AdmissionPath::LocalWorker, None)
    }

    /// A scoped Hub task, after Triage has applied the current mandate.
    /// Keep the new-request budget preflight under the admission gate: a
    /// concurrent retry must observe the first Run before testing the budget.
    pub fn accept_hub_task(&self, request: RunRequest) -> Result<(RunDto, bool)> {
        self.accept_inner(request, None, AdmissionPath::HubTask, None)
    }

    /// Like [`RunManager::accept_hub_task`], for a caller that decided under one
    /// stage authorization. The transaction refuses if another is in force.
    pub fn accept_hub_task_for_stage(
        &self,
        request: RunRequest,
        stage_id: &str,
        auth_epoch: u64,
    ) -> Result<(RunDto, bool)> {
        let stage = Some((stage_id.to_owned(), auth_epoch));
        self.accept_inner(request, None, AdmissionPath::HubTask, stage)
    }

    fn accept_inner(
        &self,
        request: RunRequest,
        guard: Option<Arc<dyn AdmissionGuard>>,
        path: AdmissionPath,
        stage: Option<(String, u64)>,
    ) -> Result<(RunDto, bool)> {
        let hub_session_id = request.hub_session_id.clone();
        let res = self.accept_inner_impl(request, guard, path, stage);
        if let Err(ref err) = res {
            if is_local_run_cap_error(err) {
                eprintln!("refusing local run dispatch for session {hub_session_id}: {err}");
            }
        }
        res
    }

    fn accept_inner_impl(
        &self,
        request: RunRequest,
        guard: Option<Arc<dyn AdmissionGuard>>,
        path: AdmissionPath,
        stage: Option<(String, u64)>,
    ) -> Result<(RunDto, bool)> {
        let _gate = self.gate.lock().map_err(|_| Error::Closed)?;
        self.ensure_accepting()?;
        if request.request_id.trim().is_empty()
            || request.request_id.len() > 256
            || request.instructions.trim().is_empty()
            || request.instructions.len() > 1024 * 1024
        {
            return Err(Error::Invalid("missing or oversized admission fields"));
        }
        let review_only = request.review_only;
        let existing = self.store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT id FROM runs WHERE hub_session_id=?1 AND request_id=?2",
                    [&request.hub_session_id, &request.request_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?)
        })?;
        if let Some(id) = existing {
            let saved = self.get(&id)?;
            let (saved_effort, saved_review_only) = self.store.read(|db| {
                Ok((
                    load_run_reasoning_effort(db, &id)?,
                    load_run_review_only(db, &id)?,
                ))
            })?;
            let same_repo = Path::new(&saved.repo_cwd) == request.repo_cwd
                || canonical_real_path(&request.repo_cwd)
                    .is_ok_and(|path| path == Path::new(&saved.repo_cwd));
            if !same_repo
                || saved.vendor != request.vendor
                || saved.model != request.model
                || saved_effort != request.reasoning_effort
                || saved_review_only != review_only
                || saved.instructions != request.instructions
                || saved.base_branch != request.base_branch
                || request
                    .ticket_id
                    .as_ref()
                    .is_some_and(|ticket| ticket != &saved.ticket_id)
            {
                return Err(Error::ConflictError);
            }
            return Ok((saved, false));
        }
        if !review_only && instructions_begin_with_review_only(&request.instructions) {
            return Err(Error::Refused(REVIEW_ONLY_FLAG_REQUIRED.into()));
        }
        match path {
            AdmissionPath::Standard => {}
            AdmissionPath::LocalWorker => self.check_local_worker_scope(
                request.vendor,
                &request.hub_session_id,
                request.ticket_id.as_deref(),
            )?,
            AdmissionPath::HubTask => {
                self.store.hub_ticket_for_dispatch(
                    &request.hub_session_id,
                    request.ticket_id.as_deref().ok_or(Error::ConflictError)?,
                    &path_text(&request.repo_cwd)?,
                )?;
            }
        }
        let repo = canonical_real_path(&request.repo_cwd)
            .map_err(|_| Error::Invalid("repository is unavailable"))?;
        let repo_text = path_text(&repo)?;
        let ticket_ref = request.ticket_id.clone();
        // Early refusal before any Git work. The transaction below decides, and
        // only under the authorization seen here.
        let seen = self.store.read(|db| {
            let expected = stage.as_ref().map(|(id, epoch)| (id.as_str(), *epoch));
            Store::check_stage_dispatch(
                db,
                &repo_text,
                ticket_ref.as_deref(),
                review_only,
                expected,
            )
        })?;
        let stage = seen.map(|slot| (slot.stage_id, slot.auth_epoch));
        if let Some(guard) = &guard {
            self.store.read(|db| guard.check(db))?;
        }
        self.store.read(check_local_run_cap)?;
        let id = new_id('r');
        self.store.read(|db| {
            let hub: Option<(String, String)> = db
                .query_row(
                    "SELECT role,repo_cwd FROM sessions WHERE id=?1",
                    [&request.hub_session_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if hub.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))
                != Some(("hub", repo_text.as_str()))
            {
                return Err(Error::ConflictError);
            }
            if let Some(ticket) = ticket_ref.as_deref() {
                if has_live_correction_turn_for_ticket(db, ticket)?
                    || has_live_manager_turn(db, &repo_text)?
                {
                    return Err(Error::BusyError);
                }
            }
            Ok(())
        })?;
        self.store.ensure_writable()?;
        let run_git = match self.git.admit(&repo, &id, &request.base_branch) {
            Ok(run_git) => run_git,
            Err(err) if err.is_stop_unconfirmed() => {
                let _ = self.quarantine_external_git_session(&request.hub_session_id);
                return Err(Error::Invalid(
                    "Git admission stop unconfirmed; workspace quarantined",
                ));
            }
            Err(_) => {
                return Err(Error::Invalid(
                    "cannot initialize immutable repository baseline",
                ));
            }
        };
        // Snapshot origin for the post-R1 publish step only; it never affects
        // admission, dispatch or verification.
        let origin = self.git.origin_snapshot(&repo);
        let effort = request.reasoning_effort;
        // Git preparation may have outlived the daemon's admission window.
        let manager = self.clone();
        let (run, created) = self.store.write(move |db|{
            manager.ensure_accepting()?;
            let stamp=now(db)?;
            let ticket=if let Some(ticket)=request.ticket_id {
                let owner:Option<String>=db.query_row("SELECT hub_session_id FROM tickets WHERE id=?1",[&ticket],|r|r.get(0)).optional()?;
                if owner.as_deref()!=Some(&request.hub_session_id) {return Err(Error::ConflictError);}
                if has_live_correction_turn_for_ticket(db, &ticket)?
                    || has_live_manager_turn(db, &repo_text)?
                {
                    return Err(Error::BusyError);
                }
                ticket
            } else {
                let ticket=new_id('t');
                db.execute("INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                    VALUES(?1,?2,?3,'Direct request','{}','explicit_user',1,'active',?4,?4)",
                    params![ticket,request.hub_session_id,repo_text,stamp])?;
                ticket
            };
            check_local_run_cap(db)?;
            let slot = Store::check_stage_dispatch(
                db,
                &repo_text,
                Some(&ticket),
                review_only,
                stage.as_ref().map(|(id, epoch)| (id.as_str(), *epoch)),
            )?;
            reserve_ticket(db,&ticket,&repo_text)?;
            let worker=new_id('s');
            let vendor=enum_value(request.vendor)?;
            let profile=format!("builtin-{vendor}");
            db.execute("INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
                VALUES(?1,?2,?3,'[]',?4)",params![profile,vendor,format!("{vendor}_cli"),stamp])?;
            db.execute("INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                VALUES(?1,?2,'worker',?3,?4,?5,?6,?7)",
                params![worker,format!("Worker {id}"),vendor,repo_text,profile,request.model.as_deref().unwrap_or("default"),stamp])?;
            db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,reasoning_effort,instructions,
                mirror_remote,base_branch,base_sha,review_only,status,created_at,updated_at)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,'pending',?15,?15)",
                params![id,ticket,request.hub_session_id,worker,request.request_id,repo_text,vendor,
                        request.model,effort.map(enum_value).transpose()?,request.instructions,path_text(&run_git.mirror)?,request.base_branch,run_git.base,i32::from(review_only),stamp])?;
            insert_run_origin_snapshot(db,&id,&origin)?;
            if let Some(slot)=&slot { Store::record_stage_run(db,&id,slot)?; }
            if let Some(guard)=&guard { guard.admitted(db,&id)?; }
            change(db,ChangeTopic::Ticket,&ticket,&ticket_state(db,&ticket)?)?;
            change(db,ChangeTopic::Run,&id,&load_run(db,&id)?)?;
            Ok((load_run(db,&id)?,true))
        })?;
        Ok((run, created))
    }

    /// Reused Runs from before host staging may still have an implicit Ticket.
    pub fn check_local_worker_scope(
        &self,
        vendor: Vendor,
        hub: &str,
        ticket: Option<&str>,
    ) -> Result<()> {
        if uses_host_staging(vendor) {
            let (saved, mandate) = self
                .store
                .hub_ticket_mandate(ticket.ok_or(STAGING_SCOPE_REQUIRED)?)?;
            if saved.hub != hub {
                return Err(Error::ConflictError);
            }
            staging_allowed_paths(&mandate)?;
        }
        Ok(())
    }

    pub fn begin(&self, id: &str, mode: TurnMode) -> Result<RunWork> {
        let _gate = self.gate.lock().map_err(|_| Error::Closed)?;
        self.store.ensure_writable()?;
        let run = self.get(id)?;
        if matches!(run.status, RunStatus::Done | RunStatus::Failed) {
            return Err(Error::ConflictError);
        }
        let occupied=self.store.read(|db|Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM turns WHERE run_id=?1 AND status='running' AND mode!='consult')",
            [id],|r|r.get::<_,bool>(0))?))?;
        if occupied {
            return Err(Error::BusyError);
        }
        let (reasoning_effort, review_only) = self.store.read(|db| {
            Ok((
                load_run_reasoning_effort(db, id)?,
                load_run_review_only(db, id)?,
            ))
        })?;
        let previous = self.store.read(|db| current_attempt(db, &run))?;
        let new = match mode {
            TurnMode::Start
                if previous.is_none()
                    && (run.status == RunStatus::Pending
                        || (run.status == RunStatus::Interrupted
                            && run.current_attempt == 0
                            && self.store.read(|db| reservation::can_restart(db, id))?)) =>
            {
                true
            }
            TurnMode::Retry
                if run.status == RunStatus::Interrupted
                    || run.resolution.as_deref() == Some("allow_retry") =>
            {
                if run.resolution.as_deref() != Some("allow_retry") {
                    if let Some(prev) = &previous {
                        if self.attempt_has_turn(prev.id)?
                            && self
                                .git
                                .reconcile(&self.attempt_git(&run, prev.attempt_no)?)
                                != BranchCheck::Absent
                        {
                            return Err(Error::ConflictError);
                        }
                    }
                }
                true
            }
            TurnMode::WorkerChat
                if matches!(
                    run.status,
                    RunStatus::Running | RunStatus::Interrupted | RunStatus::NeedsReview
                ) =>
            {
                let attempt = previous.as_ref().ok_or(Error::ConflictError)?;
                matches!(
                    attempt.status,
                    polyclave_proto::AttemptStatus::Cancelled
                        | polyclave_proto::AttemptStatus::Superseded
                ) || match self.last_writer_check(attempt.id)? {
                    Some(writer) => writer == WriterCheck::Possible,
                    None => attempt.status != polyclave_proto::AttemptStatus::Prepared,
                }
            }
            TurnMode::Correction if run.status == RunStatus::Running => {
                let attempt = previous.as_ref().ok_or(Error::ConflictError)?;
                if self.last_writer_check(attempt.id)? != Some(WriterCheck::Excluded) {
                    return Err(Error::ConflictError);
                }
                false
            }
            _ => return Err(Error::ConflictError),
        };
        if !new {
            let attempt = previous.ok_or(Error::ConflictError)?;
            let git = self.attempt_git(&run, attempt.attempt_no)?;
            if mode == TurnMode::WorkerChat
                && uses_host_staging(run.vendor)
                && !self.git.has_commit_stage_dir(&git)
            {
                return Err(Error::Invalid(
                    "This Attempt has no host staging directory. Choose Allow retry, then Retry, to create a fresh Attempt.",
                ));
            }
            let workspace = Workspace {
                cwd: PathBuf::from(&attempt.worktree_path),
                staging: self.git.staging_path(&git),
                branch: attempt.branch.clone(),
            };
            let rid = run.id.clone();
            let run = self.store.write(move |db| {
                check_activation(db, &run)?;
                let changed = db.execute(
                    "UPDATE runs SET status='running',updated_at=?2 WHERE id=?1 AND status!='running'",
                    params![rid, now(db)?],
                )?;
                let updated = load_run(db, &rid)?;
                if changed > 0 {
                    change(db, ChangeTopic::Run, &rid, &updated)?;
                }
                Ok(updated)
            })?;
            return Ok(RunWork {
                run,
                attempt,
                id: git,
                workspace,
                reasoning_effort,
                review_only,
            });
        }
        // An authorized redelivery may reuse the conversation, never an old
        // worktree, result SHA or receipt. The normal eligibility checks above
        // and the attempt budget in create_attempt still apply.
        let redelivery = match &previous {
            Some(prior) => self.attempt_has_receipt(prior.id)?,
            None => false,
        };
        let thread = previous
            .as_ref()
            .filter(|_| {
                redelivery
                    && (mode == TurnMode::Retry || run.resolution.as_deref() == Some("allow_retry"))
            })
            .and_then(|a| a.agent_thread_id.clone());
        let (attempt, git) =
            self.create_attempt(&run, previous, None, redelivery, thread.as_deref())?;
        let workspace = match self.git.prepare_attempt(&git) {
            Ok(workspace) => workspace,
            Err(err) if err.is_stop_unconfirmed() => {
                self.quarantine_external_git_attempt(
                    &run.id,
                    attempt.id,
                    attempt.attempt_no,
                    mode,
                    "Git worktree preparation stop unconfirmed; Attempt quarantined",
                )?;
                return Err(Error::Invalid(
                    "Git worktree preparation stop unconfirmed; Attempt quarantined",
                ));
            }
            Err(_) => {
                self.interrupt_unstarted_attempt(attempt)?;
                return Err(Error::Invalid("cannot prepare isolated Attempt"));
            }
        };
        let run = self.guard_prelaunch(&attempt, self.get(&run.id))?;
        Ok(RunWork {
            run,
            attempt,
            id: git,
            workspace,
            reasoning_effort,
            review_only,
        })
    }

    /// Creates the next Attempt and moves the Run to `running`. `from_sha` is
    /// the commit a revision continues from; `clear_result` drops the Run's own
    /// verified result so a revision can never inherit it.
    fn create_attempt(
        &self,
        run: &RunDto,
        previous: Option<AttemptDto>,
        from_sha: Option<&str>,
        clear_result: bool,
        inherit_thread_id: Option<&str>,
    ) -> Result<(AttemptDto, AttemptGit)> {
        let n = run
            .current_attempt
            .checked_add(1)
            .filter(|n| *n <= run.max_attempts)
            .ok_or(Error::BudgetExceededError)?;
        let git = self.attempt_git(run, n)?;
        let reserved = self.git.attempt_workspace(&git);
        let path = path_text(&reserved.cwd)?;
        let branch = reserved.branch;
        let id = run.id.clone();
        let from_sha = from_sha.map(str::to_owned);
        let inherit_thread_id = inherit_thread_id.map(str::to_owned);
        let expected = run.clone();
        let attempt = self.store.write(move |db| {
            check_activation(db, &expected)?;
            let stamp = now(db)?;
            if let Some(previous) = previous {
                db.execute(
                    "UPDATE attempts SET status='superseded',ended_at=COALESCE(ended_at,?2) WHERE id=?1",
                    params![previous.id, stamp],
                )?;
                change(
                    db,
                    ChangeTopic::Attempt,
                    &previous.id.to_string(),
                    &load_attempt(db, previous.id)?,
                )?;
            }
            db.execute(
                "INSERT INTO attempts(run_id,attempt_no,from_sha,branch,worktree_path,agent_thread_id,status,created_at)
                 VALUES(?1,?2,?3,?4,?5,?6,'prepared',?7)",
                params![id, n, from_sha, branch, path, inherit_thread_id, stamp],
            )?;
            let attempt = load_attempt(db, db.last_insert_rowid())?;
            db.execute(
                "UPDATE runs SET current_attempt=?2,status='running',detail=NULL,resolution=NULL,
                   result_sha=CASE WHEN ?4 THEN NULL ELSE result_sha END,
                   observed_sha=CASE WHEN ?4 THEN NULL ELSE observed_sha END,
                   result_source=CASE WHEN ?4 THEN NULL ELSE result_source END,
                   accepted_attempt_id=CASE WHEN ?4 THEN NULL ELSE accepted_attempt_id END,
                   updated_at=?3
                 WHERE id=?1",
                params![id, n, stamp, clear_result],
            )?;
            change(db, ChangeTopic::Attempt, &attempt.id.to_string(), &attempt)?;
            change(db, ChangeTopic::Run, &id, &load_run(db, &id)?)?;
            Ok(attempt)
        })?;
        Ok((attempt, git))
    }

    /// Starts a PR-gate revision: a fresh Attempt branched from the previous
    /// Attempt's R1-verified SHA, with the Run's immutable baseline untouched.
    ///
    /// The Run's own verified result is cleared first, so the revised commit
    /// needs its own accepted receipt: a missing one leaves the Run in
    /// `needs_review` with no `result_sha`, which the PR gate refuses. The prior
    /// SHA and any approval of it are never reused.
    pub fn begin_revision(&self, id: &str) -> Result<RunWork> {
        let _gate = self.gate.lock().map_err(|_| Error::Closed)?;
        self.store.ensure_writable()?;
        let run = self.get(id)?;
        let Some(prior) = self.r1_verified_sha(&run)? else {
            return Err(Error::ConflictError);
        };
        let occupied = self.store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE run_id=?1 AND status='running' AND mode!='consult')",
                [id],
                |r| r.get::<_, bool>(0),
            )?)
        })?;
        if occupied {
            return Err(Error::BusyError);
        }
        let (reasoning_effort, review_only) = self.store.read(|db| {
            Ok((
                load_run_reasoning_effort(db, id)?,
                load_run_review_only(db, id)?,
            ))
        })?;
        let previous = self.store.read(|db| current_attempt(db, &run))?;
        let inherit_thread_id = previous.as_ref().and_then(|a| a.agent_thread_id.clone());
        let (attempt, git) = self.create_attempt(
            &run,
            previous,
            Some(&prior),
            true,
            inherit_thread_id.as_deref(),
        )?;
        let workspace = match self.git.prepare_revision_attempt(&git, &prior) {
            Ok(workspace) => workspace,
            Err(err) if err.is_stop_unconfirmed() => {
                self.quarantine_external_git_attempt(
                    &run.id,
                    attempt.id,
                    attempt.attempt_no,
                    TurnMode::Retry,
                    "Git revision preparation stop unconfirmed; Attempt quarantined",
                )?;
                return Err(Error::Invalid(
                    "Git revision preparation stop unconfirmed; Attempt quarantined",
                ));
            }
            Err(_) => {
                self.interrupt_unstarted_attempt(attempt)?;
                return Err(Error::Invalid("cannot prepare the revision Attempt"));
            }
        };
        let run = self.guard_prelaunch(&attempt, self.get(&run.id))?;
        Ok(RunWork {
            run,
            attempt,
            id: git,
            workspace,
            reasoning_effort,
            review_only,
        })
    }

    pub(crate) fn attempt_has_receipt(&self, attempt_id: i64) -> Result<bool> {
        self.store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM results WHERE attempt_id=?1 AND accepted=1)",
                [attempt_id],
                |row| row.get(0),
            )?)
        })
    }

    pub(crate) fn attempt_has_possible_writer(&self, attempt_id: i64) -> Result<bool> {
        self.store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE attempt_id=?1 AND mode!='consult' AND writer_check='possible')",
                [attempt_id],
                |row| row.get(0),
            )?)
        })
    }

    pub(crate) fn quarantine_attempt_writer(
        &self,
        work: &RunWork,
        turn_id: i64,
        detail: &str,
    ) -> Result<()> {
        let rid = work.run.id.clone();
        let aid = work.attempt.id;
        let attempt_no = work.attempt.attempt_no;
        let detail = detail.to_owned();
        let boot = polyclave_os::boot_epoch().unwrap_or_default();
        let fallback_token = format!("git-quarantine-{}", new_id('g'));
        self.store.write(move |db| {
            let stamp = now(db)?;
            let updated_turn = db.execute(
                "UPDATE turns
                 SET writer_check='possible',
                     mcp_revoked=1,
                     end_reason=COALESCE(end_reason, 'host_lost'),
                     boot_epoch=CASE WHEN boot_epoch='' THEN ?3 ELSE boot_epoch END
                 WHERE id=?1 AND attempt_id=?2",
                params![turn_id, aid, boot],
            )?;
            if updated_turn > 0 {
                change(
                    db,
                    ChangeTopic::Turn,
                    &turn_id.to_string(),
                    &crate::runner::load_turn(db, turn_id)?,
                )?;
            } else {
                let current = load_run(db, &rid)?;
                db.execute(
                    "INSERT INTO turns(
                        session_id, run_id, attempt_id, mode, status, phase,
                        host_instance_id, boot_epoch, mcp_token, mcp_revoked,
                        end_reason, writer_check, started_at, ended_at
                     ) VALUES(?1, ?2, ?3, 'retry', 'interrupted', 'authorized', 'host-git', ?4, ?5, 1, 'host_lost', 'possible', ?6, ?6)",
                    params![
                        current.worker_session_id,
                        rid,
                        aid,
                        boot,
                        fallback_token,
                        stamp,
                    ],
                )?;
                let inserted_id = db.last_insert_rowid();
                change(
                    db,
                    ChangeTopic::Turn,
                    &inserted_id.to_string(),
                    &crate::runner::load_turn(db, inserted_id)?,
                )?;
            }
            let updated_attempt = db.execute(
                "UPDATE attempts
                 SET status='cancelled',
                     ended_at=COALESCE(ended_at, ?2)
                 WHERE id=?1 AND status!='cancelled'",
                params![aid, stamp],
            )?;
            if updated_attempt > 0 {
                change(
                    db,
                    ChangeTopic::Attempt,
                    &aid.to_string(),
                    &load_attempt(db, aid)?,
                )?;
            }
            let current = load_run(db, &rid)?;
            if current.current_attempt == attempt_no
                && !matches!(current.status, RunStatus::Done | RunStatus::Failed)
            {
                db.execute(
                    "UPDATE runs
                     SET status='needs_review',
                         detail=?2,
                         result_sha=NULL,
                         accepted_attempt_id=NULL,
                         result_source=NULL,
                         updated_at=?3
                     WHERE id=?1",
                    params![rid, detail, stamp],
                )?;
                let updated = load_run(db, &rid)?;
                change(db, ChangeTopic::Run, &rid, &updated)?;
                record_settlement(db, &updated)?;
            }
            Ok(())
        })
    }

    fn quarantine_external_git_attempt(
        &self,
        run_id: &str,
        attempt_id: i64,
        attempt_no: u32,
        mode: TurnMode,
        detail: &str,
    ) -> Result<()> {
        let rid = run_id.to_owned();
        let detail = detail.to_owned();
        let boot = polyclave_os::boot_epoch().unwrap_or_default();
        let token = format!("git-quarantine-{}", new_id('g'));
        self.store.write(move |db| {
            let stamp = now(db)?;
            let current = load_run(db, &rid)?;
            let mode_str = enum_value(mode)?;
            db.execute(
                "INSERT INTO turns(
                    session_id, run_id, attempt_id, mode, status, phase,
                    host_instance_id, boot_epoch, mcp_token, mcp_revoked,
                    end_reason, writer_check, started_at, ended_at
                 ) VALUES(?1, ?2, ?3, ?4, 'interrupted', 'authorized', 'host-git', ?5, ?6, 1, 'host_lost', 'possible', ?7, ?7)",
                params![
                    current.worker_session_id,
                    rid,
                    attempt_id,
                    mode_str,
                    boot,
                    token,
                    stamp,
                ],
            )?;
            let turn_id = db.last_insert_rowid();
            change(
                db,
                ChangeTopic::Turn,
                &turn_id.to_string(),
                &crate::runner::load_turn(db, turn_id)?,
            )?;
            if !matches!(current.status, RunStatus::Done | RunStatus::Failed) {
                let updated_attempt = db.execute(
                    "UPDATE attempts
                     SET status='cancelled',
                         ended_at=COALESCE(ended_at, ?2)
                     WHERE id=?1 AND status!='cancelled'",
                    params![attempt_id, stamp],
                )?;
                if updated_attempt > 0 {
                    change(
                        db,
                        ChangeTopic::Attempt,
                        &attempt_id.to_string(),
                        &load_attempt(db, attempt_id)?,
                    )?;
                }
                if current.current_attempt == attempt_no {
                    db.execute(
                        "UPDATE runs
                         SET status='needs_review',
                             detail=?2,
                             result_sha=NULL,
                             accepted_attempt_id=NULL,
                             result_source=NULL,
                             updated_at=?3
                         WHERE id=?1",
                        params![rid, detail, stamp],
                    )?;
                    let updated = load_run(db, &rid)?;
                    change(db, ChangeTopic::Run, &rid, &updated)?;
                    record_settlement(db, &updated)?;
                }
            }
            Ok(())
        })
    }

    fn quarantine_external_git_by_number(
        &self,
        run_id: &str,
        attempt_no: u32,
        detail: &str,
    ) -> Result<()> {
        let attempt_id: Option<i64> = self.store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT id FROM attempts WHERE run_id=?1 AND attempt_no=?2",
                    params![run_id, attempt_no],
                    |r| r.get(0),
                )
                .optional()?)
        })?;
        if let Some(attempt_id) = attempt_id {
            self.quarantine_external_git_attempt(
                run_id,
                attempt_id,
                attempt_no,
                TurnMode::Retry,
                detail,
            )?;
        }
        Ok(())
    }

    fn quarantine_external_git_session(&self, session_id: &str) -> Result<()> {
        let session_id = session_id.to_owned();
        let boot = polyclave_os::boot_epoch().unwrap_or_default();
        let token = format!("git-quarantine-{}", new_id('g'));
        self.store.write(move |db| {
            let stamp = now(db)?;
            db.execute(
                "INSERT INTO turns(
                    session_id, run_id, attempt_id, mode, status, phase,
                    host_instance_id, boot_epoch, mcp_token, mcp_revoked,
                    end_reason, writer_check, started_at, ended_at
                 ) VALUES(?1, NULL, NULL, 'hub', 'interrupted', 'authorized', 'host-git', ?2, ?3, 1, 'host_lost', 'possible', ?4, ?4)",
                params![session_id, boot, token, stamp],
            )?;
            let turn_id = db.last_insert_rowid();
            change(
                db,
                ChangeTopic::Turn,
                &turn_id.to_string(),
                &crate::runner::load_turn(db, turn_id)?,
            )?;
            Ok(())
        })
    }

    /// A missing live row is not an exit observation. In particular, old
    /// finalizers sometimes wrote "host_lost/excluded" even after a failed
    /// same-boot hard stop. A consult never establishes Worker quiescence.
    pub(crate) fn last_writer_check(&self, attempt_id: i64) -> Result<Option<WriterCheck>> {
        if self.attempt_has_possible_writer(attempt_id)? {
            return Ok(Some(WriterCheck::Possible));
        }
        let last = self.store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT COALESCE(writer_check='excluded' AND end_reason IS NOT NULL, 0),
                        CASE WHEN end_reason='host_lost' THEN boot_epoch END
                 FROM turns WHERE attempt_id=?1 AND mode!='consult' ORDER BY id DESC LIMIT 1",
                    [attempt_id],
                    |row| Ok((row.get::<_, bool>(0)?, row.get::<_, Option<String>>(1)?)),
                )
                .optional()?)
        })?;
        Ok(last.map(|(excluded, lost_boot)| {
            if excluded
                && lost_boot.is_none_or(|boot| {
                    polyclave_os::hard_stop_excludes_writers()
                        || polyclave_os::boot_epoch()
                            .is_ok_and(|current| !boot.is_empty() && current != boot)
                })
            {
                WriterCheck::Excluded
            } else {
                WriterCheck::Possible
            }
        }))
    }

    pub(crate) fn attempt_has_turn(&self, attempt_id: i64) -> Result<bool> {
        self.store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE attempt_id=?1)",
                [attempt_id],
                |row| row.get(0),
            )?)
        })
    }

    /// Every fallible read or turn insertion after preparing an Attempt must
    /// either reach the launcher or settle this generation first.
    pub(crate) fn guard_prelaunch<T>(&self, attempt: &AttemptDto, result: Result<T>) -> Result<T> {
        if result.is_err() {
            self.interrupt_unstarted_attempt(attempt.clone())?;
        }
        result
    }

    /// A failed launch cannot unwind a newer generation or a live turn.
    /// Isolate a fresh, partially prepared workspace, but retain previous
    /// turns and evidence on a continuation that failed to start.
    pub(crate) fn interrupt_unstarted_attempt(&self, attempt: AttemptDto) -> Result<()> {
        self.store.write(move |db| {
            let stamp = now(db)?;
            let changed = db.execute(
                "UPDATE runs SET status=CASE WHEN observed_sha IS NOT NULL OR accepted_attempt_id IS NOT NULL
                      OR EXISTS (SELECT 1 FROM results WHERE attempt_id=?4) THEN 'needs_review' ELSE 'interrupted' END,
                    detail=COALESCE(detail,'Worker turn did not start'),updated_at=?3
                 WHERE id=?1 AND current_attempt=?2 AND status='running'
                   AND NOT EXISTS (SELECT 1 FROM turns WHERE run_id=?1 AND status='running')",
                params![attempt.run_id, attempt.attempt_no, stamp, attempt.id],
            )?;
            if changed == 0 {
                return Ok(());
            }
            if db.execute(
                "UPDATE attempts SET ended_at=?2,
                    status=CASE WHEN status='prepared' THEN 'superseded' ELSE 'interrupted' END
                 WHERE id=?1 AND (status='running' OR (status='prepared'
                    AND NOT EXISTS (SELECT 1 FROM turns WHERE attempt_id=?1)))",
                params![attempt.id, stamp],
            )? == 1 {
                change(db, ChangeTopic::Attempt, &attempt.id.to_string(), &load_attempt(db, attempt.id)?)?;
            }
            let run = load_run(db, &attempt.run_id)?;
            reservation::release_unstarted(db, &run)?;
            change(db, ChangeTopic::Run, &run.id, &run)
        })
    }

    pub fn commit_for_run(&self, run: &RunDto) -> Result<Option<crate::mirror::CommitSummary>> {
        let Some(sha) = run.result_sha.as_ref().or(run.observed_sha.as_ref()) else {
            return Ok(None);
        };
        self.git
            .commit_summary(&self.attempt_git(run, run.current_attempt)?, sha)
            .map(Some)
            .map_err(|_| Error::Invalid("mirror is unavailable for the selected commit"))
    }

    /// The Run's `result_sha` only when the host itself verified it.
    ///
    /// Provenance is read from the ledger, not from the message: R1 must have
    /// classified the Run (`result_source='agent'`, a completed Run, no open
    /// reason in `detail`) and the accepted Attempt must still hold an
    /// accepted `submit_result` receipt for exactly that SHA. A human accept
    /// keeps `result_source='user'` and stores no receipt, so it can close the
    /// Run for a person but never feeds auto-publish, review or merge.
    pub fn r1_verified_sha(&self, run: &RunDto) -> Result<Option<String>> {
        let Some(sha) = run.result_sha.clone().filter(|s| !s.trim().is_empty()) else {
            return Ok(None);
        };
        if run.result_source != Some(ResultSource::Agent)
            || run.status != RunStatus::Done
            || run.detail.is_some()
        {
            return Ok(None);
        }
        let Some(attempt) = run.accepted_attempt_id else {
            return Ok(None);
        };
        if self.attempt_has_possible_writer(attempt)? {
            return Ok(None);
        }
        let receipt: Option<String> = self.store.read(move |db| {
            Ok(db
                .query_row(
                    "SELECT json_extract(payload_json,'$.sha') FROM results
                     WHERE attempt_id=?1 AND accepted=1",
                    [attempt],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten())
        })?;
        Ok((receipt.as_deref() == Some(sha.as_str())).then_some(sha))
    }

    /// Approval evidence for the Run's current Attempt only: the accepted
    /// `submit_result` receipt (with the Worker's own notes), the latest
    /// `report_progress` claim, and every test result recorded for exactly one
    /// SHA. Nothing from an older Attempt, and no result from another SHA, is
    /// returned.
    pub fn evidence_for_run(&self, run: &RunDto) -> Result<RunEvidenceDto> {
        let (id, number) = (run.id.clone(), run.current_attempt);
        self.store.read(move |db| {
            // The SHA the test rows belong to: verified result first, else the
            // observed tip. Both come from the Run, never from a message.
            let test_sha: Option<String> = db
                .query_row(
                    "SELECT COALESCE(result_sha, observed_sha) FROM runs WHERE id=?1",
                    [&id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
            let test_results = match &test_sha {
                Some(sha) => polyclave_store::test_results_for_sha(db, &id, sha)?,
                None => Vec::new(),
            };
            let attempt: Option<i64> = db
                .query_row(
                    "SELECT id FROM attempts WHERE run_id=?1 AND attempt_no=?2",
                    params![id, number],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(attempt) = attempt else {
                return Ok(RunEvidenceDto {
                    attempt_no: number,
                    receipt_sha: None,
                    worker_claim: None,
                    test_sha,
                    receipt_tests: None,
                    receipt_tests_status: None,
                    receipt_not_done: None,
                    blocked_reason: None,
                    test_results,
                });
            };
            let receipt: Option<ReceiptRow> = db
                .query_row(
                    "SELECT json_extract(payload_json,'$.sha'),
                            json_extract(payload_json,'$.tests'),
                            json_extract(payload_json,'$.tests_status'),
                            json_extract(payload_json,'$.not_done')
                     FROM results WHERE attempt_id=?1 AND accepted=1
                     ORDER BY id DESC LIMIT 1",
                    [attempt],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let (receipt_sha, receipt_tests, receipt_tests_status, receipt_not_done) = match receipt
            {
                Some((sha, tests, status, not_done)) => (
                    sha,
                    tests,
                    status.as_deref().and_then(TestStatus::parse),
                    not_done,
                ),
                None => (None, None, None, None),
            };
            let worker_claim = db
                .query_row(
                    "SELECT json_extract(e.payload_json,'$.text') FROM events e
                     JOIN turns t ON t.id=e.turn_id
                     WHERE t.attempt_id=?1 AND e.event_kind='progress'
                     ORDER BY e.id DESC LIMIT 1",
                    [attempt],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
            let blocked_reason = blocked_reason(db, attempt, None)?;
            Ok(RunEvidenceDto {
                attempt_no: number,
                receipt_sha,
                worker_claim,
                test_sha,
                receipt_tests,
                receipt_tests_status,
                receipt_not_done,
                blocked_reason,
                test_results,
            })
        })
    }

    pub(crate) fn attempt_git(&self, run: &RunDto, number: u32) -> Result<AttemptGit> {
        let mirror = self.store.read(|db| {
            Ok(db.query_row(
                "SELECT mirror_remote FROM runs WHERE id=?1",
                [&run.id],
                |r| r.get::<_, String>(0),
            )?)
        })?;
        Ok(AttemptGit {
            run: RunGit {
                repo: run.repo_cwd.clone().into(),
                mirror: mirror.into(),
                id: run.id.clone(),
                base: run.base_sha.clone(),
            },
            number,
        })
    }

    /// Fast-forwards the Run's `polyclave/<runId>` branch in its repository to
    /// `head` (see [`MirrorManager::publish_result_branch`]).
    pub fn publish_result_branch(
        &self,
        run: &RunDto,
        head: &str,
    ) -> Result<crate::mirror::PublishOutcome> {
        let attempt = self.attempt_git(run, 1)?;
        self.git
            .publish_result_branch(&attempt.run, head)
            .map_err(|error| match error {
                crate::GitError::Invalid(reason) => Error::Invalid(reason),
                _ => Error::Invalid("host could not publish the result branch"),
            })
    }

    /// Refuses `/api/runs/{id}/cancel` while a correction turn on the Run or
    /// a manager turn on its repository is live.
    pub fn ensure_cancel_allowed(&self, id: &str) -> Result<()> {
        let repo_cwd = match self.get(id) {
            Ok(run) => run.repo_cwd,
            Err(Error::NotFound) => return Ok(()),
            Err(err) => return Err(err),
        };
        self.store.read(|db| {
            if has_live_correction_turn_for_run(db, id)? || has_live_manager_turn(db, &repo_cwd)? {
                return Err(Error::BusyError);
            }
            Ok(())
        })
    }

    pub fn resolve(&self, id: &str, decision: Resolution, note: &str) -> Result<RunDto> {
        self.resolve_seen(id, decision, note, None)
    }
    pub fn resolve_seen(
        &self,
        id: &str,
        decision: Resolution,
        note: &str,
        seen_sha: Option<&str>,
    ) -> Result<RunDto> {
        self.resolve_seen_by(id, decision, note, seen_sha, ResolutionActor::Unknown)
    }

    pub fn resolve_seen_by(
        &self,
        id: &str,
        decision: Resolution,
        note: &str,
        seen_sha: Option<&str>,
        actor: ResolutionActor,
    ) -> Result<RunDto> {
        let actor = match actor {
            ResolutionActor::LocalClient => "local_client".to_owned(),
            ResolutionActor::Device(id) => format!("device:{id}"),
            ResolutionActor::Unknown => "unknown".to_owned(),
        };
        if note.len() > 4096 || note.trim().is_empty() {
            return Err(Error::Invalid("resolution requires a note"));
        }
        let _guard = self.gate.lock().map_err(|_| Error::Closed)?;
        let run = self.get(id)?;
        if !resolution_allowed(&run, decision) {
            return Err(Error::ConflictError);
        }
        let busy = self.store.read(|db| {
            let run_busy = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE run_id=?1 AND status='running')",
                [id],
                |r| r.get::<_, bool>(0),
            )?;
            Ok(run_busy || has_live_manager_turn(db, &run.repo_cwd)?)
        })?;
        if busy {
            return Err(Error::BusyError);
        }
        let a = self.attempt_git(&run, run.current_attempt)?;
        let tip = match decision {
            Resolution::Accept => match self.git.reconcile(&a) {
                BranchCheck::Present { tip, .. } if seen_sha == Some(tip.as_str()) => Some(tip),
                _ => return Err(Error::ConflictError),
            },
            _ => None,
        };
        let id = id.to_owned();
        let note = note.to_owned();
        let completed=self.store.write(move|db|{
            let r=load_run(db,&id)?;
            if r.current_attempt != run.current_attempt || !resolution_allowed(&r, decision) {
                return Err(Error::ConflictError);
            }
            let stamp=now(db)?;
            let attempt=current_attempt(db,&r)?;
            if db.query_row("SELECT EXISTS(SELECT 1 FROM turns WHERE run_id=?1 AND status='running')",[&id],|r|r.get::<_,bool>(0))?
                || has_live_manager_turn(db, &r.repo_cwd)?
            {
                return Err(Error::BusyError);
            }
            if matches!(decision, Resolution::ConfirmFailed) {
                db.execute(
                    "UPDATE runs SET resolution='confirm_failed',result_source='user',updated_at=?2 WHERE id=?1",
                    params![id, stamp],
                )?;
            } else {
                let (status,resolution,source,accepted_id)=match decision {
                    Resolution::Accept=>{
                        if let Some(a)=&attempt {
                            db.execute("UPDATE attempts SET status='completed',ended_at=COALESCE(ended_at,?2) WHERE id=?1",params![a.id,stamp])?;
                            change(db,ChangeTopic::Attempt,&a.id.to_string(),&load_attempt(db,a.id)?)?;
                        }
                        ("done","accept",Some("user"),attempt.as_ref().map(|a|a.id))
                    }
                    Resolution::Fail=>("failed","fail",None,None),
                    Resolution::AllowRetry=>{
                        if r.current_attempt>=r.max_attempts{return Err(Error::BudgetExceededError);}
                        if let Some(a)=&attempt {
                            db.execute("UPDATE attempts SET status='superseded',ended_at=COALESCE(ended_at,?2) WHERE id=?1",params![a.id,stamp])?;
                            change(db,ChangeTopic::Attempt,&a.id.to_string(),&load_attempt(db,a.id)?)?;
                        }
                        ("interrupted","allow_retry",None,None)
                    }
                    Resolution::ConfirmFailed=>unreachable!(),
                };
                db.execute("UPDATE runs SET status=?2,result_sha=?3,result_source=?4,resolution=?5,accepted_attempt_id=COALESCE(?6,accepted_attempt_id),detail=NULL,updated_at=?7 WHERE id=?1",
                    params![id,status,tip,source,resolution,accepted_id,stamp])?;
            }
            let result=load_run(db,&id)?;
            Store::record_run_resolution(db, &r, &result, attempt.as_ref().map(|a| a.id), &actor, &note)?;
            record_settlement(db, &result)?;
            Ok(result)
        })?;
        if !matches!(decision, Resolution::ConfirmFailed) {
            if let Some(sha) = completed.result_sha.as_deref() {
                self.sync_verified(&a, sha)?;
            }
        }
        Ok(completed)
    }

    /// On restart, retry only a recorded, still-authoritative pullback.
    /// Older ledgers have no intents; absence of a local branch is not one.
    pub(crate) fn retry_pending_result_sync(&self) -> Result<()> {
        let rows=self.store.read(|db|{
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='pending_result_sync')",
                [],|r|r.get(0))?;
            if !exists {return Ok(Vec::new());}
            let mut q=db.prepare(
                "SELECT p.run_id,p.attempt_no,p.sha FROM pending_result_sync p
                 JOIN runs r ON r.id=p.run_id AND r.status='done' AND r.current_attempt=p.attempt_no AND r.result_sha=p.sha
                 JOIN attempts a ON a.id=r.accepted_attempt_id AND a.run_id=r.id AND a.attempt_no=p.attempt_no AND a.status='completed'
                 WHERE NOT EXISTS (SELECT 1 FROM turns t WHERE t.attempt_id=a.id AND (t.status='running' OR t.writer_check='possible'))
                   AND NOT EXISTS (SELECT 1 FROM pr_gates g WHERE g.status='merged'
                     AND (g.run_id=r.id OR (g.kind='job_branch' AND g.ticket_id=r.ticket_id)))")?;
            let rows=q.query_map([],|row| Ok((row.get::<_,String>(0)?, row.get::<_,u32>(1)?,row.get::<_,String>(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        for (id, number, sha) in rows {
            let run = self.get(&id)?;
            if run.status != RunStatus::Done
                || run.current_attempt != number
                || run.result_sha.as_ref() != Some(&sha)
            {
                continue;
            }
            let attempt = self.attempt_git(&run, number)?;
            match self.git.sync_done(&attempt, &sha) {
                Ok(()) => self.acknowledge_result_sync(&attempt, &sha)?,
                Err(err) if err.is_stop_unconfirmed() => {
                    self.quarantine_external_git_by_number(
                        &attempt.run.id,
                        attempt.number,
                        "Git result sync stop unconfirmed; Attempt quarantined",
                    )?;
                }
                Err(_) => {}
            }
        }
        Ok(())
    }

    fn acknowledge_result_sync(&self, a: &AttemptGit, sha: &str) -> Result<()> {
        let (id, number, sha) = (a.run.id.clone(), a.number, sha.to_owned());
        self.store.write(move |db| {
            db.execute(
                "DELETE FROM pending_result_sync WHERE run_id=?1 AND attempt_no=?2 AND sha=?3",
                params![id, number, sha],
            )?;
            Ok(())
        })
    }

    /// Terminal state is durable before any pullback. Failure only records a warning.
    pub(crate) fn sync_verified(&self, a: &AttemptGit, sha: &str) -> Result<()> {
        match self.git.sync_done(a, sha) {
            Ok(()) => self.acknowledge_result_sync(a, sha)?,
            Err(err) if err.is_stop_unconfirmed() => {
                self.quarantine_external_git_by_number(
                    &a.run.id,
                    a.number,
                    "Git result sync stop unconfirmed; Attempt quarantined",
                )?;
                let id = a.run.id.clone();
                self.store.write(move |db| {
                    change(
                        db,
                        ChangeTopic::HubReceipt,
                        &id,
                        &json!({"warning":"result sync stop unconfirmed; Attempt quarantined"}),
                    )
                })?;
            }
            Err(_) => {
                let id = a.run.id.clone();
                self.store.write(move |db| {
                    change(
                        db,
                        ChangeTopic::HubReceipt,
                        &id,
                        &json!({"warning":"result could not be pulled back; resync is safe"}),
                    )
                })?;
            }
        }
        Ok(())
    }

    pub(crate) fn verdict(
        &self,
        work: &RunWork,
        writer: WriterCheck,
        turn: Option<i64>,
    ) -> Result<Verdict> {
        let current = self.store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT json_extract(payload_json,'$.sha'),
                            json_type(payload_json,'$.complete'),
                            json_extract(payload_json,'$.report')
                     FROM results WHERE attempt_id=?1 AND accepted=1",
                    [work.attempt.id],
                    |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()?)
        })?;
        let branch = self.git.reconcile(&work.id);
        let safety = writer == WriterCheck::Possible || branch == BranchCheck::Unreadable;
        let mut verdict = if work.review_only {
            classify_review_run(
                writer,
                current.as_ref().map(|(sha, _, report)| ReviewReceipt {
                    sha: sha.as_deref(),
                    report: report.as_deref(),
                }),
                branch,
            )
        } else {
            classify_run(
                writer,
                current.as_ref().and_then(|(sha, _, _)| sha.as_deref()),
                branch,
            )
        };
        if current.is_none() && !safety {
            let reason = self.store.read(|db| {
                let turn = match turn {
                    Some(turn) => Some(turn),
                    None => db
                        .query_row(
                            "SELECT id FROM turns WHERE attempt_id=?1 ORDER BY id DESC LIMIT 1",
                            [work.attempt.id],
                            |r| r.get(0),
                        )
                        .optional()?,
                };
                match turn {
                    Some(turn) => blocked_reason(db, work.attempt.id, Some(turn)),
                    None => Ok(None),
                }
            })?;
            if let Some(reason) = reason {
                verdict.status = RunStatus::NeedsReview;
                verdict.result_sha = None;
                verdict.detail = Some(format!(
                    "worker blocked: {}",
                    reason.chars().take(500).collect::<String>()
                ));
            }
        }
        if verdict.status == RunStatus::Done
            && current
                .as_ref()
                .is_some_and(|(_, complete, _)| complete.as_deref() == Some("false"))
        {
            verdict.status = RunStatus::NeedsReview;
            verdict.result_sha = None;
            verdict.detail = Some("worker reported the work incomplete".into());
        }
        Ok(verdict)
    }

    pub(crate) fn old_work(&self, id: &str, attempt_id: i64) -> Result<RunWork> {
        let run = self.get(id)?;
        let (reasoning_effort, review_only) = self.store.read(|db| {
            Ok((
                load_run_reasoning_effort(db, id)?,
                load_run_review_only(db, id)?,
            ))
        })?;
        let attempt = self.store.read(|db| load_attempt(db, attempt_id))?;
        if attempt.run_id != run.id {
            return Err(Error::ConflictError);
        }
        let a = self.attempt_git(&run, attempt.attempt_no)?;
        let workspace = Workspace {
            cwd: attempt.worktree_path.clone().into(),
            staging: self.git.staging_path(&a),
            branch: attempt.branch.clone(),
        };
        Ok(RunWork {
            run,
            attempt,
            id: a,
            workspace,
            reasoning_effort,
            review_only,
        })
    }
}

impl HostTools for RunManager {
    fn commit_and_stage(
        &self,
        scope: &AttemptScope,
        turn_id: i64,
        message: &str,
        paths: Option<&[String]>,
    ) -> Result<String> {
        let work = self.old_work(&scope.run, scope.id)?;
        if work.review_only {
            return Err(Error::Invalid("review-only Runs cannot commit or stage"));
        }
        if work.run.current_attempt != scope.number
            || work.attempt.attempt_no != scope.number
            || work.attempt.branch != scope.branch
            || work.run.base_sha != scope.base
            || work.run.repo_cwd != scope.repo
            || !uses_host_staging(work.run.vendor)
            || self.attempt_has_possible_writer(scope.id)?
        {
            return Err(Error::ConflictError);
        }
        let (_, mandate) = self.store.hub_ticket_mandate(&work.run.ticket_id)?;
        let allowed = staging_allowed_paths(&mandate)?;
        let from_sha = self.store.attempt_from_sha(scope.id)?;
        let store = self.store.clone();
        let attempt_id = scope.id;
        self.git
            .commit_and_stage(
                &work.id,
                from_sha.as_deref(),
                message,
                paths,
                &allowed,
                move || {
                    store
                        .read(|db| {
                            Ok(db.query_row(
                                "SELECT EXISTS(SELECT 1 FROM turns t JOIN runs r ON r.id=t.run_id
                             JOIN attempts a ON a.id=t.attempt_id AND a.run_id=r.id
                             WHERE t.id=?1 AND t.attempt_id=?2 AND t.status='running'
                               AND t.phase='authorized' AND t.mcp_revoked=0
                               AND t.mode IN ('start','retry','correction','worker_chat')
                               AND a.status='running' AND a.attempt_no=r.current_attempt
                               AND r.status='running' AND NOT EXISTS
                                   (SELECT 1 FROM results WHERE attempt_id=a.id AND accepted=1))",
                                params![turn_id, attempt_id],
                                |row| row.get(0),
                            )?)
                        })
                        .unwrap_or(false)
                },
            )
            .map_err(|error| {
                if error.is_stop_unconfirmed() {
                    let _ = self.quarantine_attempt_writer(
                        &work,
                        turn_id,
                        "Git staging stop unconfirmed; Attempt quarantined",
                    );
                    return Error::ConflictError;
                }
                match error {
                    crate::GitError::Invalid(reason) => Error::Invalid(reason),
                    _ => Error::Invalid("Host could not stage this Attempt"),
                }
            })
    }

    fn verified_tip(&self, scope: &AttemptScope, sha: &str) -> Result<bool> {
        let work = self.old_work(&scope.run, scope.id)?;
        if work.attempt.attempt_no != scope.number
            || work.attempt.branch != scope.branch
            || work.run.base_sha != scope.base
            || self.attempt_has_possible_writer(scope.id)?
        {
            return Err(Error::ConflictError);
        }
        match self
            .git
            .with_run_scope(&work.run.id, || self.git.reconcile(&work.id))
        {
            BranchCheck::Unreadable => Err(Error::Invalid("mirror read failed")),
            BranchCheck::Present { tip, problem: None } => Ok(tip == sha),
            _ => Ok(false),
        }
    }
    fn consult_read_only(&self, scope: &AttemptScope, _question: &str) -> Result<String> {
        let work = self.old_work(&scope.run, scope.id)?;
        // The phase 1A local advisor surface exposes only host-owned, read-only facts.
        Ok(format!(
            "Run {} uses base {} and Attempt {}.",
            work.run.id, work.run.base_sha, work.attempt.attempt_no
        ))
    }
}

/// Vendors whose Workers commit through the host `commit_and_stage` tool
/// instead of pushing with shell Git.
pub fn uses_host_staging(vendor: Vendor) -> bool {
    polyclave_adapters::vendor_capabilities(vendor).uses_host_staging
}

const STAGING_SCOPE_REQUIRED: Error = Error::Invalid(
    "Host staging requires a Ticket with allowed paths. Create a scoped Ticket and dispatch from it.",
);

fn staging_allowed_paths(mandate: &serde_json::Value) -> Result<Vec<String>> {
    mandate
        .get("allowed_paths")
        .cloned()
        .and_then(|paths| serde_json::from_value(paths).ok())
        .filter(|paths: &Vec<String>| {
            !paths.is_empty() && paths.iter().all(|path| !path.trim().is_empty())
        })
        .ok_or(STAGING_SCOPE_REQUIRED)
}

pub(crate) fn path_text(p: &Path) -> Result<String> {
    p.to_str()
        .map(str::to_owned)
        .ok_or(Error::Invalid("host paths must be valid Unicode"))
}
/// Persist the exact generation and verified SHA in the settlement transaction,
/// before either a Git failure or a crash can lose the intent. Never synthesize
/// work for older terminal rows whose branches might have been deliberately removed.
pub(crate) fn record_settlement(db: &Connection, run: &RunDto) -> Result<()> {
    if let (RunStatus::Done, Some(sha)) = (run.status, run.result_sha.as_deref()) {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS pending_result_sync(
            run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
            attempt_no INTEGER NOT NULL, sha TEXT NOT NULL,
            PRIMARY KEY(run_id,attempt_no,sha));",
        )?;
        db.execute("INSERT INTO pending_result_sync(run_id,attempt_no,sha) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING",
            params![run.id,run.current_attempt,sha])?;
    }
    change(db, ChangeTopic::Run, &run.id, run)
}

pub(crate) fn change<T: Serialize>(
    db: &Connection,
    topic: ChangeTopic,
    id: &str,
    t: &T,
) -> Result<()> {
    Store::append_change(db, topic, id, &serde_json::to_value(t)?)?;
    Ok(())
}
fn ticket_state(db: &Connection, id: &str) -> Result<serde_json::Value> {
    Ok(db.query_row("SELECT status,max_runs,runs_used FROM tickets WHERE id=?1",[id],
        |r|Ok(json!({"id":id,"status":r.get::<_,String>(0)?,"max_runs":r.get::<_,u32>(1)?,"runs_used":r.get::<_,u32>(2)?})))?)
}

const RUN_COLUMNS:&str="id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,context_refs_json,
    base_branch,base_sha,status,current_attempt,max_attempts,accepted_attempt_id,detail,result_sha,observed_sha,result_source,resolution,created_at,updated_at";
pub(crate) fn load_run(db: &Connection, id: &str) -> Result<RunDto> {
    let mut run = db
        .query_row(
            &format!("SELECT {RUN_COLUMNS} FROM runs WHERE id=?1"),
            [id],
            row_run,
        )
        .optional()?
        .ok_or(Error::NotFound)?;
    run.stuck_commands = polyclave_store::stuck_commands_for_run(db, &run.id)?;
    Ok(run)
}
fn row_run(r: &Row<'_>) -> rusqlite::Result<RunDto> {
    Ok(RunDto {
        id: r.get(0)?,
        ticket_id: r.get(1)?,
        hub_session_id: r.get(2)?,
        worker_session_id: r.get(3)?,
        request_id: r.get(4)?,
        repo_cwd: r.get(5)?,
        vendor: decode_enum(&r.get::<_, String>(6)?)?,
        model: r.get(7)?,
        instructions: r.get(8)?,
        context_refs_json: r
            .get::<_, Option<String>>(9)?
            .map(|s| parse_json(s, 9))
            .transpose()?,
        base_branch: r.get(10)?,
        base_sha: r.get(11)?,
        status: decode_enum(&r.get::<_, String>(12)?)?,
        current_attempt: r.get(13)?,
        max_attempts: r.get(14)?,
        accepted_attempt_id: r.get(15)?,
        detail: r.get(16)?,
        result_sha: r.get(17)?,
        observed_sha: r.get(18)?,
        result_source: r
            .get::<_, Option<String>>(19)?
            .as_deref()
            .map(decode_enum)
            .transpose()?,
        resolution: r.get(20)?,
        stuck_commands: Vec::new(),
        created_at: r.get(21)?,
        updated_at: r.get(22)?,
    })
}
fn load_run_reasoning_effort(db: &Connection, id: &str) -> Result<Option<ReasoningEffort>> {
    let raw: Option<String> = db
        .query_row("SELECT reasoning_effort FROM runs WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .flatten();
    Ok(raw.as_deref().map(decode_enum).transpose()?)
}

fn load_run_review_only(db: &Connection, id: &str) -> Result<bool> {
    Ok(db
        .query_row(
            "SELECT COALESCE(review_only,0) FROM runs WHERE id=?1",
            [id],
            |r| r.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false))
}

pub(crate) fn load_attempt(db: &Connection, id: i64) -> Result<AttemptDto> {
    db.query_row("SELECT id,run_id,attempt_no,branch,worktree_path,agent_thread_id,corrections,status,created_at,ended_at FROM attempts WHERE id=?1",
        [id],|r|Ok(AttemptDto{id:r.get(0)?,run_id:r.get(1)?,attempt_no:r.get(2)?,branch:r.get(3)?,worktree_path:r.get(4)?,
            agent_thread_id:r.get(5)?,corrections:r.get(6)?,status:decode_enum(&r.get::<_,String>(7)?)?,created_at:r.get(8)?,ended_at:r.get(9)?}))
        .optional()?.ok_or(Error::NotFound)
}
fn current_attempt(db: &Connection, r: &RunDto) -> Result<Option<AttemptDto>> {
    let id = db
        .query_row(
            "SELECT id FROM attempts WHERE run_id=?1 AND attempt_no=?2",
            params![r.id, r.current_attempt],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|a| load_attempt(db, a)).transpose()
}

fn has_live_manager_turn(db: &Connection, repo_cwd: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM turns t
            JOIN sessions s ON s.id = t.session_id
            WHERE t.status='running' AND t.mode='manager' AND s.role='manager' AND s.repo_cwd=?1
        )",
        [repo_cwd],
        |r| r.get::<_, bool>(0),
    )?)
}

fn has_live_correction_turn_for_run(db: &Connection, run_id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM turns
            WHERE run_id=?1 AND status='running' AND mode='correction'
        )",
        [run_id],
        |r| r.get::<_, bool>(0),
    )?)
}

fn has_live_correction_turn_for_ticket(db: &Connection, ticket_id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM turns t
            JOIN runs r ON r.id = t.run_id
            WHERE r.ticket_id=?1 AND t.status='running' AND t.mode='correction'
        )",
        [ticket_id],
        |r| r.get::<_, bool>(0),
    )?)
}

fn resolution_allowed(run: &RunDto, decision: Resolution) -> bool {
    match decision {
        Resolution::ConfirmFailed => run.status == RunStatus::Failed && run.resolution.is_none(),
        Resolution::Accept | Resolution::Fail | Resolution::AllowRetry => {
            matches!(run.status, RunStatus::NeedsReview | RunStatus::Interrupted)
        }
    }
}

impl RunManager {
    pub fn read_review_diff(
        &self,
        id: &str,
        scope: &Path,
        allow_path: impl Fn(&str) -> bool,
    ) -> Result<(Vec<String>, String)> {
        let r = self.get(id)?;
        if Path::new(&r.repo_cwd) != scope {
            return Err(Error::Refused(
                "run belongs to a different repository".into(),
            ));
        }
        let tip = r
            .result_sha
            .as_ref()
            .or(r.observed_sha.as_ref())
            .ok_or_else(|| Error::Refused("run has no result or observed SHA".into()))?;
        let git = self
            .attempt_git(&r, r.current_attempt)
            .map_err(|e| Error::Refused(format!("cannot load run attempt: {e}")))?;
        self.git
            .review_diff(&git, tip, allow_path)
            .map_err(|e| Error::Refused(format!("cannot read run diff: {e}")))
    }
}

#[cfg(test)]
mod tests {
    mod admission;
    mod build_sweep;
    mod disk;
    mod reclaim;
    use super::*;

    #[test]
    fn review_diff_explains_repository_mismatch() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000001", "failed", None);
        assert!(runs
            .read_review_diff("r00000001", Path::new("/other"), |_| true)
            .unwrap_err()
            .to_string()
            .contains("different repository"));
    }

    #[test]
    fn review_diff_explains_missing_sha() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000001", "failed", None);
        assert!(runs
            .read_review_diff("r00000001", Path::new("/repo"), |_| true)
            .unwrap_err()
            .to_string()
            .contains("no result or observed SHA"));
    }

    #[test]
    fn review_diff_explains_git_failure() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000001", "failed", Some("bad"));
        assert!(runs
            .read_review_diff("r00000001", Path::new("/repo"), |_| true)
            .unwrap_err()
            .to_string()
            .contains("cannot read run diff"));
    }

    #[test]
    fn review_diff_explains_attempt_metadata_failure() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000001", "failed", Some("bad"));
        store
            .write(|db| {
                db.execute(
                    "UPDATE runs SET mirror_remote=x'00' WHERE id='r00000001'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        assert!(runs
            .read_review_diff("r00000001", Path::new("/repo"), |_| true)
            .unwrap_err()
            .to_string()
            .contains("cannot load run attempt"));
    }

    #[test]
    fn review_diff_explains_missing_run() {
        let (_dir, _store, runs) = test_manager();
        assert!(runs
            .read_review_diff("missing", Path::new("/repo"), |_| true)
            .unwrap_err()
            .to_string()
            .contains("not found"));
    }

    mod scheduling;

    fn test_manager() -> (tempfile::TempDir, Store, RunManager) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("db")).unwrap();
        let mirror = Arc::new(MirrorManager::new(dir.path()).unwrap());
        let runs = RunManager::new(store.clone(), mirror);
        (dir, store, runs)
    }

    fn seed_run(store: &Store, id: &str, status: &str, result_sha: Option<&str>) {
        let id = id.to_owned();
        let status = status.to_owned();
        let result_sha = result_sha.map(str::to_owned);
        store
            .write(move |db| {
                db.execute(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','Test','codex_cli','[]','now')
                     ON CONFLICT(id) DO NOTHING",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub','/repo','p','default','now')
                     ON CONFLICT(id) DO NOTHING",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,'Worker','worker','/repo','p','default','now')",
                    [&id],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                     VALUES('t1','hub','/repo','Test','{}','explicit_user','active','now','now')
                     ON CONFLICT(id) DO NOTHING",
                    [],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,result_sha,created_at,updated_at)
                     VALUES(?1,'t1','hub',?1,?1,'/repo','codex','do','/mirror','main','base',?2,?3,'now','now')",
                    params![&id, &status, result_sha],
                )?;
                db.execute(
                    "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(?1,1,'agent/run/a1','/tmp/wt','failed','now')",
                    [&id],
                )?;
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn dispatch_space_guard_checks_state_volume_before_begin() {
        use crate::runner::{TurnRunner, DEFAULT_MIN_FREE_BYTES};
        let (dir, store, runs) = test_manager();
        assert_eq!(runs.min_free_bytes().unwrap(), DEFAULT_MIN_FREE_BYTES);
        runs.set_min_free_bytes(100).unwrap();
        let state = dir.path().to_path_buf();
        let expected = state.clone();
        let low = TurnRunner::for_sweep_test(runs.clone(), state.clone()).with_free_space_probe(
            move |path| {
                assert_eq!(path, expected);
                Ok(99)
            },
        );
        for revision in [false, true] {
            let result = if revision {
                low.schedule_revision("missing", String::new())
            } else {
                low.schedule("missing", TurnMode::Start, String::new())
            };
            let error = result.unwrap_err().to_string();
            assert!(error.contains("99") && error.contains("100"), "{error}");
        }
        let high = TurnRunner::for_sweep_test(runs, state).with_free_space_probe(|_| Ok(101));
        assert!(matches!(
            high.schedule("missing", TurnMode::Start, String::new()),
            Err(Error::NotFound)
        ));
        seed_run(&store, "r00000001", "failed", None);
        let request = RunRequest {
            hub_session_id: "hub".into(),
            request_id: "r00000001".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: "/repo".into(),
            instructions: "do".into(),
            base_branch: "main".into(),
            ticket_id: None,
            review_only: false,
        };
        assert!(low.check_new_dispatch(&request).is_ok());
        let mut new_request = request;
        new_request.request_id = "new".into();
        assert!(matches!(
            low.check_new_dispatch(&new_request),
            Err(Error::Refused(_))
        ));
    }

    #[test]
    fn sweep_respects_running_attempt_and_run_age() {
        let (dir, store, runs) = test_manager();
        for (id, status, attempt) in [
            ("r00000001", "failed", "running"),
            ("r00000002", "failed", "failed"),
            ("r00000003", "done", "completed"),
            ("r00000004", "done", "completed"),
        ] {
            seed_run(&store, id, status, None);
            let path = dir.path().join("worktrees").join(format!("{id}-a1"));
            std::fs::create_dir_all(&path).unwrap();
            crate::worktree::create_build_cache(
                dir.path(),
                &path,
                &path.join("target"),
                &[("data", b"cache")],
            )
            .unwrap();
            let path = path.to_string_lossy().into_owned();
            let id = id.to_owned();
            let attempt = attempt.to_owned();
            store
                .write(move |db| {
                    db.execute(
                        "UPDATE attempts SET worktree_path=?2,status=?3 WHERE run_id=?1",
                        params![id, path, attempt],
                    )?;
                    db.execute("UPDATE runs SET updated_at=CASE WHEN id IN ('r00000002','r00000003') THEN strftime('%Y-%m-%dT%H:%M:%fZ','now','-25 hours') ELSE strftime('%Y-%m-%dT%H:%M:%fZ','now') END WHERE id=?1", [&id])?;
                    Ok(())
                })
                .unwrap();
        }
        runs.sweep_build_caches_at(std::time::SystemTime::now(), &[])
            .unwrap();
        assert!(dir.path().join("worktrees/r00000001-a1/target").exists());
        assert!(!dir.path().join("worktrees/r00000002-a1/target").exists());
        assert!(!dir.path().join("worktrees/r00000003-a1/target").exists());
        assert!(dir.path().join("worktrees/r00000004-a1/target").exists());
        runs.sweep_build_caches_at(
            std::time::SystemTime::now() + std::time::Duration::from_secs(25 * 3600),
            &[],
        )
        .unwrap();
        assert!(!dir.path().join("worktrees/r00000003-a1/target").exists());
        assert!(dir.path().join("worktrees/r00000001-a1/target").exists());
        assert!(!dir.path().join("worktrees/r00000004-a1/target").exists());
    }

    #[test]
    fn shared_cache_never_adopts_existing_or_unrecognized_files() {
        let (dir, store, runs) = test_manager();
        let checkout = dir.path().join("repo");
        std::fs::create_dir(&checkout).unwrap();
        let target = runs.shared_cargo_target_dir(&checkout);
        let user = target.parent().unwrap().join("unregistered");
        std::fs::create_dir(&user).unwrap();
        std::fs::write(user.join("only"), b"retain").unwrap();
        seed_run(&store, "r00000010", "done", None);
        let repo = checkout.to_string_lossy().into_owned();
        store
            .write(move |db| {
                db.execute(
                    "UPDATE runs SET repo_cwd=?1,updated_at='2001-01-01'",
                    [repo],
                )?;
                Ok(())
            })
            .unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(25 * 3600);
        assert_eq!(runs.sweep_build_caches_at(later, &[]).unwrap(), (1, 0));
        assert!(!target.exists());
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("source"), b"keep").unwrap();
        assert_eq!(runs.shared_cargo_target_dir(&checkout), target);
        assert_eq!(runs.sweep_build_caches_at(later, &[]).unwrap(), (0, 0));
        assert_eq!(std::fs::read(target.join("source")).unwrap(), b"keep");
        assert_eq!(std::fs::read(user.join("only")).unwrap(), b"retain");
    }

    #[test]
    fn shared_cargo_target_dir_lives_under_cache_dir_and_is_swept_and_counted() {
        let (dir, store, mut runs) = test_manager();
        let cache_dir = dir.path().join("polyclave-cache");
        runs = runs.with_cache_dir(cache_dir.clone());
        let checkout = dir.path().join("checkout");
        std::fs::create_dir_all(&checkout).unwrap();

        let target_dir = crate::worktree::shared_cargo_target_dir(&cache_dir, &checkout);
        assert!(
            target_dir.starts_with(&cache_dir),
            "{target_dir:?} not under {cache_dir:?}"
        );
        assert_ne!(target_dir, checkout.join("target"));

        std::fs::create_dir_all(target_dir.parent().unwrap()).unwrap();
        let payload = b"shared-cargo-artifacts";
        crate::worktree::create_build_cache(
            dir.path(),
            &checkout,
            &target_dir,
            &[("lib.rlib", payload)],
        )
        .unwrap();
        assert_eq!(runs.shared_cargo_target_dir(&checkout), target_dir);

        let repo_str = checkout.to_string_lossy().into_owned();
        seed_run(&store, "r00000010", "done", None);
        store
            .write({
                let repo_str = repo_str.clone();
                move |db| {
                    db.execute("UPDATE tickets SET repo_cwd=?1 WHERE id='t1'", [&repo_str])?;
                    db.execute(
                        "UPDATE runs SET repo_cwd=?1, updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now','-25 hours') WHERE id='r00000010'",
                        [&repo_str],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        let gate = store
            .create_job_branch_pr_gate(
                polyclave_store::NewJobBranchPrGate {
                    run_id: "r00000010".into(),
                    ticket_id: "t1".into(),
                    repo_slug: "local/checkout".into(),
                    job_branch: "lead/cache-sweep".into(),
                    base_branch: "main".into(),
                    base_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                    head_sha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
                    touched_paths: vec!["src/**".into()],
                },
                None,
                None,
                None,
            )
            .unwrap();
        store
            .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::AwaitingChecks)
            .unwrap();

        // While the gate is active in awaiting_checks, the shared Cargo target dir is kept.
        let (kept_count, kept_bytes) = runs
            .sweep_build_caches_at(
                std::time::SystemTime::now() + std::time::Duration::from_secs(25 * 3600),
                &[],
            )
            .unwrap();
        assert_eq!((kept_count, kept_bytes), (0, 0));
        assert!(target_dir.exists());

        // Once the gate settles and is > 24h old, sweep removes the shared Cargo target dir
        // and counts its bytes in `(count, bytes)`.
        store
            .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Merged)
            .unwrap();
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(25 * 3600);
        let (swept_count, swept_bytes) = runs.sweep_build_caches_at(future, &[]).unwrap();
        assert_eq!(swept_count, 1);
        assert_eq!(swept_bytes, payload.len() as u64);
        assert!(!target_dir.exists());
        assert_eq!(
            std::fs::read_dir(crate::worktree::shared_cargo_target_root(&cache_dir))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn dispatch_space_guard_counts_separate_cache_volume() {
        use crate::runner::TurnRunner;
        let (dir, _store, mut runs) = test_manager();
        let state = dir.path().to_path_buf();
        let cache_dir = dir.path().join("separate-cache");
        std::fs::create_dir_all(&cache_dir).unwrap();
        runs = runs.with_cache_dir(cache_dir.clone());
        runs.set_min_free_bytes(100).unwrap();

        let state_check = state.clone();
        let cache_check = cache_dir.clone();
        let runner = TurnRunner::for_sweep_test(runs.clone(), state.clone()).with_free_space_probe(
            move |path| {
                if path == state_check {
                    Ok(200)
                } else if path == cache_check {
                    Ok(90)
                } else {
                    Ok(200)
                }
            },
        );
        let err = runner
            .check_free_space()
            .expect_err("low cache volume must be refused");
        let msg = err.to_string();
        assert!(msg.contains("90") && msg.contains("100"), "{msg}");

        let ok_runner = TurnRunner::for_sweep_test(runs, state).with_free_space_probe(|_| Ok(150));
        ok_runner.check_free_space().unwrap();
    }

    #[test]
    fn schedule_can_acquire_gate_while_sweep_waits_to_remove() {
        use crate::runner::TurnRunner;
        let (dir, store, runs) = test_manager();
        seed_run(&store, "r00000001", "failed", None);
        let path = dir.path().join("worktrees/r00000001-a1");
        std::fs::create_dir_all(&path).unwrap();
        crate::worktree::create_build_cache(dir.path(), &path, &path.join("target"), &[]).unwrap();
        let stored = path.to_string_lossy().into_owned();
        store
            .write(move |db| {
                db.execute(
                    "UPDATE attempts SET worktree_path=?1 WHERE run_id='r00000001'",
                    [stored],
                )?;
                db.execute("UPDATE runs SET updated_at='2001-01-01'", [])?;
                Ok(())
            })
            .unwrap();
        let runner = TurnRunner::for_sweep_test(runs.clone(), dir.path().to_path_buf());
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let sweep = std::thread::spawn(move || {
            runs.sweep_build_caches_with_hook(std::time::SystemTime::now(), &[], None, || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            })
            .unwrap();
        });
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let schedule = std::thread::spawn(move || {
            let result = runner.schedule("missing", TurnMode::Start, String::new());
            done_tx.send(result.is_err()).unwrap();
        });
        let completed = done_rx.recv_timeout(std::time::Duration::from_secs(10));
        release_tx.send(()).unwrap();
        sweep.join().unwrap();
        schedule.join().unwrap();
        assert!(completed.unwrap());
        assert!(!path.join("target").exists());
    }

    #[cfg(unix)]
    #[test]
    fn sweep_accepts_an_alias_for_the_worktree_parent() {
        let (dir, store, runs) = test_manager();
        seed_run(&store, "r00000002", "failed", None);
        let path = dir.path().join("worktrees/r00000002-a1");
        std::fs::create_dir_all(&path).unwrap();
        crate::worktree::create_build_cache(dir.path(), &path, &path.join("target"), &[]).unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(dir.path().join("worktrees"), &alias).unwrap();
        let stored = alias.join("r00000002-a1").to_string_lossy().into_owned();
        store
            .write(move |db| {
                db.execute(
                    "UPDATE attempts SET worktree_path=?1 WHERE run_id='r00000002'",
                    [stored],
                )?;
                db.execute("UPDATE runs SET updated_at='2001-01-01'", [])?;
                Ok(())
            })
            .unwrap();
        runs.sweep_build_caches_at(std::time::SystemTime::now(), &[])
            .unwrap();
        assert!(!path.join("target").exists());
    }

    #[test]
    fn sweep_rechecks_active_set_after_snapshot() {
        let (dir, store, runs) = test_manager();
        seed_run(&store, "r00000001", "failed", None);
        let path = dir.path().join("worktrees/r00000001-a1");
        std::fs::create_dir_all(&path).unwrap();
        crate::worktree::create_build_cache(dir.path(), &path, &path.join("target"), &[]).unwrap();
        let stored = path.to_string_lossy().into_owned();
        store
            .write(move |db| {
                db.execute(
                    "UPDATE attempts SET worktree_path=?1 WHERE run_id='r00000001'",
                    [stored],
                )?;
                db.execute("UPDATE runs SET updated_at='2001-01-01'", [])?;
                Ok(())
            })
            .unwrap();
        let mut active = crate::runner::Active::new();
        active.insert(
            "r00000001".into(),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let jobs = Mutex::new(active);
        runs.sweep_build_caches_with_hook(std::time::SystemTime::now(), &[], Some(&jobs), || {})
            .unwrap();
        assert!(path.join("target").exists());
    }

    #[test]
    fn manual_resolution_notes_never_become_verified_on_other_decision_paths() {
        let (_dir, store, runs) = test_manager();
        for (id, status, decision) in [
            ("r00000001", "failed", Resolution::ConfirmFailed),
            ("r00000002", "needs_review", Resolution::Fail),
            ("r00000003", "interrupted", Resolution::AllowRetry),
        ] {
            seed_run(&store, id, status, None);
            let result = runs.resolve(id, decision, "manual reason").unwrap();
            assert!(store.find_memory(Default::default()).unwrap().is_empty());
            store.read(|db| {
                let (actor, resolution, sha): (String,String,Option<String>) = db.query_row(
                    "SELECT created_by, json_extract(evidence_json,'$.resolution'), json_extract(evidence_json,'$.seen_sha')
                     FROM memory_items WHERE source_run_id=?1 AND content='manual reason' AND status='archived'",
                    [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
                assert_eq!(actor, "unknown");
                assert_eq!(Some(resolution), result.resolution);
                assert_eq!(sha, None);
                Ok(())
            }).unwrap();
        }
    }

    #[test]
    fn confirm_failed_closes_a_failed_run_without_changing_it() {
        let (_dir, store, runs) = test_manager();
        let sha = "a".repeat(40);
        seed_run(&store, "r00000001", "failed", Some(&sha));
        let before_attempt = store
            .read(|db| {
                db.query_row(
                    "SELECT id,run_id,attempt_no,branch,worktree_path,agent_thread_id,corrections,status,created_at,ended_at FROM attempts WHERE run_id='r00000001'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, u32>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, u32>(6)?,
                            r.get::<_, String>(7)?,
                            r.get::<_, String>(8)?,
                            r.get::<_, Option<String>>(9)?,
                        ))
                    },
                )
                .map_err(Into::into)
            })
            .unwrap();

        let updated = runs
            .resolve_seen(
                "r00000001",
                Resolution::ConfirmFailed,
                "accepted failure after inspection",
                None,
            )
            .unwrap();
        assert_eq!(updated.status, RunStatus::Failed);
        assert_eq!(updated.resolution.as_deref(), Some("confirm_failed"));
        assert_eq!(
            updated.result_source,
            Some(polyclave_proto::ResultSource::User)
        );
        assert_eq!(updated.result_sha.as_deref(), Some(sha.as_str()));
        assert_eq!(updated.accepted_attempt_id, None);

        let after_attempt = store
            .read(|db| {
                db.query_row(
                    "SELECT id,run_id,attempt_no,branch,worktree_path,agent_thread_id,corrections,status,created_at,ended_at FROM attempts WHERE run_id='r00000001'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, u32>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, u32>(6)?,
                            r.get::<_, String>(7)?,
                            r.get::<_, String>(8)?,
                            r.get::<_, Option<String>>(9)?,
                        ))
                    },
                )
                .map_err(Into::into)
            })
            .unwrap();
        assert_eq!(before_attempt, after_attempt);
    }

    #[test]
    fn confirm_failed_refuses_a_reviewable_run() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000002", "needs_review", None);
        assert!(matches!(
            runs.resolve_seen("r00000002", Resolution::ConfirmFailed, "note", None),
            Err(Error::ConflictError)
        ));
    }

    #[test]
    fn confirm_failed_needs_a_note() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000003", "failed", None);
        assert!(matches!(
            runs.resolve_seen("r00000003", Resolution::ConfirmFailed, "   ", None),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn confirm_failed_is_refused_twice() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000004", "failed", None);
        runs.resolve_seen("r00000004", Resolution::ConfirmFailed, "first note", None)
            .unwrap();
        assert!(matches!(
            runs.resolve_seen("r00000004", Resolution::ConfirmFailed, "second note", None),
            Err(Error::ConflictError)
        ));
    }

    #[test]
    fn resolve_seen_refuses_while_correction_or_manager_turn_runs_and_recovers_after() {
        let (_dir, store, runs) = test_manager();
        seed_run(&store, "r00000005", "needs_review", None);
        store
            .write(|db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr','Manager','manager','/repo','p','default','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(1,'r00000005','r00000005',1,'correction','running','authorized','h','b','tok-corr','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        assert!(matches!(
            runs.resolve_seen("r00000005", Resolution::Fail, "note", None),
            Err(Error::BusyError)
        ));

        // End the correction turn, start a manager turn on the same repo.
        store
            .write(|db| {
                db.execute("UPDATE turns SET status='completed' WHERE id=1", [])?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(2,'mgr',NULL,NULL,'manager','running','authorized','h','b','tok-mgr','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        assert!(matches!(
            runs.resolve_seen("r00000005", Resolution::Fail, "note", None),
            Err(Error::BusyError)
        ));

        // Once the manager turn ends, resolve_seen succeeds.
        store
            .write(|db| {
                db.execute("UPDATE turns SET status='completed' WHERE id=2", [])?;
                Ok(())
            })
            .unwrap();
        let resolved = runs
            .resolve_seen("r00000005", Resolution::Fail, "note", None)
            .unwrap();
        assert_eq!(resolved.status, RunStatus::Failed);
    }

    #[test]
    fn accept_reusing_ticket_refuses_while_correction_or_manager_turn_runs_and_recovers_after() {
        let (dir, store, runs) = test_manager();
        let repo_dir = dir.path().join("repo");
        std::fs::create_dir_all(&repo_dir).unwrap();
        assert!(std::process::Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(&repo_dir)
            .output()
            .unwrap()
            .status
            .success());
        std::fs::write(repo_dir.join("README.md"), "hi\n").unwrap();
        assert!(std::process::Command::new("git")
            .args(["add", "README.md"])
            .current_dir(&repo_dir)
            .output()
            .unwrap()
            .status
            .success());
        assert!(std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "init",
            ])
            .current_dir(&repo_dir)
            .output()
            .unwrap()
            .status
            .success());
        let repo_canonical = polyclave_os::canonical_real_path(&repo_dir).unwrap();
        let repo_str = repo_canonical.to_string_lossy().into_owned();

        store
            .write({
                let repo_str = repo_str.clone();
                move |db| {
                    db.execute(
                        "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                         VALUES('p','Test','codex_cli','[]','now')",
                        [],
                    )?;
                    db.execute(
                        "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('hub','Hub','hub',?1,'p','default','now'),
                               ('w1','Worker','worker',?1,'p','default','now'),
                               ('mgr','Manager','manager',?1,'p','default','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                         VALUES('t1','hub',?1,'Test','{\"goal\":\"g\",\"allowed_paths\":[\"README.md\"]}','explicit_user',4,'active','now','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                         VALUES('r1','t1','hub','w1','req-1',?1,'codex','do','/mirror','main','base','running','now','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                         VALUES(1,'r1',1,'agent/r1/a1','/tmp/wt','running','now')",
                        [],
                    )?;
                    db.execute(
                        "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                         VALUES(1,'w1','r1',1,'correction','running','authorized','h','b','tok-corr','now')",
                        [],
                    )?;
                    Ok(())
                }
            })
            .unwrap();

        let make_req = |req_id: &str| RunRequest {
            hub_session_id: "hub".into(),
            request_id: req_id.into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: repo_canonical.clone(),
            instructions: "second".into(),
            base_branch: "main".into(),
            ticket_id: Some("t1".into()),
            review_only: false,
        };

        // Refused while correction turn is running on Ticket's Run.
        assert!(matches!(
            runs.accept(make_req("req-2")),
            Err(Error::BusyError)
        ));

        // End correction turn, start manager turn on same repo.
        store
            .write(|db| {
                db.execute("UPDATE turns SET status='completed' WHERE id=1", [])?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(2,'mgr',NULL,NULL,'manager','running','authorized','h','b','tok-mgr','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        assert!(matches!(
            runs.accept(make_req("req-3")),
            Err(Error::BusyError)
        ));

        // End manager turn -> dispatch reusing the same Ticket succeeds.
        store
            .write(|db| {
                db.execute("UPDATE turns SET status='completed' WHERE id=2", [])?;
                Ok(())
            })
            .unwrap();
        let (created_run, created) = runs.accept(make_req("req-4")).unwrap();
        assert!(created);
        assert_eq!(created_run.ticket_id, "t1");
    }

    fn init_git_repo(repo_dir: &Path) -> PathBuf {
        std::fs::create_dir_all(repo_dir).unwrap();
        for args in [
            vec!["init", "-b", "main"],
            vec!["config", "user.name", "Test"],
            vec!["config", "user.email", "test@example.invalid"],
        ] {
            assert!(std::process::Command::new("git")
                .args(&args)
                .current_dir(repo_dir)
                .output()
                .unwrap()
                .status
                .success());
        }
        std::fs::write(repo_dir.join("README.md"), "hi\n").unwrap();
        assert!(std::process::Command::new("git")
            .args(["add", "README.md"])
            .current_dir(repo_dir)
            .output()
            .unwrap()
            .status
            .success());
        assert!(std::process::Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(repo_dir)
            .output()
            .unwrap()
            .status
            .success());
        polyclave_os::canonical_real_path(repo_dir).unwrap()
    }

    fn seed_hub_and_ticket(store: &Store, repo_str: &str, ticket_id: &str, max_runs: u32) {
        store
            .write({
                let repo_str = repo_str.to_owned();
                let ticket_id = ticket_id.to_owned();
                move |db| {
                    db.execute(
                        "INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
                         VALUES('p','Test','codex_cli','[]','now')",
                        [],
                    )?;
                    db.execute(
                        "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('hub','Hub','hub',?1,'p','default','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                         VALUES(?1,'hub',?2,'Test','{\"goal\":\"g\",\"allowed_paths\":[\"README.md\"]}','explicit_user',?3,'active','now','now')",
                        params![ticket_id, repo_str, max_runs],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
    }

    #[test]
    fn local_run_cap_at_2_refuses_third_and_accepts_after_one_finishes() {
        let (dir, store, runs) = test_manager();
        let repo = init_git_repo(&dir.path().join("repo"));
        let repo_str = repo.to_string_lossy().into_owned();
        seed_hub_and_ticket(&store, &repo_str, "t1", 10);

        assert_eq!(runs.local_run_cap().unwrap(), DEFAULT_LOCAL_RUN_CAP);
        assert_eq!(runs.set_local_run_cap(2).unwrap(), 2);
        assert_eq!(runs.local_run_cap().unwrap(), 2);

        let make_req = |req_id: &str| RunRequest {
            hub_session_id: "hub".into(),
            request_id: req_id.into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: repo.clone(),
            instructions: "do work".into(),
            base_branch: "main".into(),
            ticket_id: Some("t1".into()),
            review_only: false,
        };

        let (r1, created1) = runs.accept(make_req("req-1")).unwrap();
        assert!(created1);
        let (r2, created2) = runs.accept(make_req("req-2")).unwrap();
        assert!(created2);

        // Move r2 to running; both pending and running count toward the cap.
        store
            .write({
                let r2_id = r2.id.clone();
                move |db| {
                    db.execute("UPDATE runs SET status='running' WHERE id=?1", [&r2_id])?;
                    Ok(())
                }
            })
            .unwrap();

        let err = runs.accept(make_req("req-3")).unwrap_err();
        assert!(is_local_run_cap_error(&err), "unexpected error: {err:?}");
        assert!(
            err.to_string().contains('2'),
            "error must name the cap: {err}"
        );

        // Idempotent replay of req-1 still succeeds even at the cap.
        let (replayed, created_replay) = runs.accept(make_req("req-1")).unwrap();
        assert!(!created_replay);
        assert_eq!(replayed.id, r1.id);

        // When one finishes, the next is accepted.
        store
            .write({
                let r1_id = r1.id.clone();
                move |db| {
                    db.execute("UPDATE runs SET status='done' WHERE id=?1", [&r1_id])?;
                    Ok(())
                }
            })
            .unwrap();

        let (r3, created3) = runs.accept(make_req("req-3")).unwrap();
        assert!(created3);
        assert_ne!(r3.id, r1.id);
    }

    #[test]
    fn local_run_cap_defaults_to_3_ignores_done_failed_and_mesh_and_keeps_ticket_max_runs() {
        let (dir, store, runs) = test_manager();
        let repo = init_git_repo(&dir.path().join("repo"));
        let repo_str = repo.to_string_lossy().into_owned();
        seed_hub_and_ticket(&store, &repo_str, "t_big", 10);
        seed_hub_and_ticket(&store, &repo_str, "t_one", 1);

        let make_req = |ticket_id: &str, req_id: &str| RunRequest {
            hub_session_id: "hub".into(),
            request_id: req_id.into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: repo.clone(),
            instructions: "do work".into(),
            base_branch: "main".into(),
            ticket_id: Some(ticket_id.into()),
            review_only: false,
        };

        // Insert a done Run, a failed Run, and a mesh-admitted pending Run: none count toward local cap.
        store
            .write({
                let repo_str = repo_str.clone();
                move |db| {
                    db.execute(
                        "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('w_done','W','worker',?1,'p','default','now'),
                               ('w_fail','W','worker',?1,'p','default','now'),
                               ('w_mesh','W','worker',?1,'p','default','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                         VALUES('r_done','t_big','hub','w_done','done-req',?1,'codex','do','/m','main','b','done','now','now'),
                               ('r_fail','t_big','hub','w_fail','fail-req',?1,'codex','do','/m','main','b','failed','now','now'),
                               ('r_mesh','t_big','hub','w_mesh','mesh-req',?1,'codex','do','/m','main','b','pending','now','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO mesh_admissions(run_id,node_id,created_at) VALUES('r_mesh','node-1','now')",
                        [],
                    )?;
                    Ok(())
                }
            })
            .unwrap();

        // Default cap is 3: 3 local dispatches succeed, 4th is refused naming 3.
        let (r1, _) = runs.accept(make_req("t_big", "l-1")).unwrap();
        let (_, _) = runs.accept(make_req("t_big", "l-2")).unwrap();
        let (_, _) = runs.accept(make_req("t_big", "l-3")).unwrap();
        let err = runs.accept(make_req("t_big", "l-4")).unwrap_err();
        assert!(is_local_run_cap_error(&err), "unexpected error: {err:?}");
        assert!(
            err.to_string().contains('3'),
            "error must name default cap 3: {err}"
        );

        // Free two slots: one done, one failed.
        store
            .write({
                let r1_id = r1.id.clone();
                move |db| {
                    db.execute("UPDATE runs SET status='failed' WHERE id=?1", [&r1_id])?;
                    Ok(())
                }
            })
            .unwrap();

        // t_one has max_runs=1: first dispatch succeeds, second is refused by BudgetExceededError (not local cap).
        let (t1_run, _) = runs.accept(make_req("t_one", "one-1")).unwrap();
        store
            .write(move |db| {
                db.execute("UPDATE runs SET status='done' WHERE id=?1", [&t1_run.id])?;
                Ok(())
            })
            .unwrap();
        assert!(matches!(
            runs.accept(make_req("t_one", "one-2")),
            Err(Error::BudgetExceededError)
        ));
    }

    #[test]
    fn review_only_flag_and_verdict_allow_report_without_commit_and_refuse_normal_run() {
        let (dir, store, runs) = test_manager();
        let repo = init_git_repo(&dir.path().join("repo"));
        let repo_str = repo.to_string_lossy().into_owned();
        seed_hub_and_ticket(&store, &repo_str, "t1", 10);

        for directive in [
            "Review only, do not change files",
            "  review-only: inspect main",
        ] {
            let err = runs
                .accept(RunRequest {
                    hub_session_id: "hub".into(),
                    request_id: "rev-refused".into(),
                    vendor: Vendor::Codex,
                    model: None,
                    reasoning_effort: None,
                    repo_cwd: repo.clone(),
                    instructions: directive.into(),
                    base_branch: "main".into(),
                    ticket_id: Some("t1".into()),
                    review_only: false,
                })
                .unwrap_err();
            assert_eq!(
                err.to_string(),
                "instructions say review only; pass review_only=true",
                "{directive}"
            );
        }

        // Explicit `review_only: true` is honoured independent of instruction text.
        let (rev_run, _) = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "rev-1".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo.clone(),
                instructions: "inspect main and summarize findings".into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: true,
            })
            .unwrap();
        let work = runs.begin(&rev_run.id, TurnMode::Start).unwrap();
        assert!(work.review_only);
        assert!(runs
            .commit_and_stage(
                &polyclave_adapters::mcp::AttemptScope {
                    id: work.attempt.id,
                    number: work.attempt.attempt_no,
                    run: work.run.id.clone(),
                    repo: work.run.repo_cwd.clone(),
                    branch: work.attempt.branch.clone(),
                    mirror: String::new(),
                    base: work.run.base_sha.clone(),
                },
                1,
                "commit",
                None,
            )
            .is_err());
        store
            .write({
                let run_id = work.run.id.clone();
                let worker_session_id = work.run.worker_session_id.clone();
                let branch = work.attempt.branch.clone();
                let attempt_id = work.attempt.id;
                move |db| {
                    db.execute(
                        "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                         VALUES(10,?1,?2,?3,'start','running','authorized','h','b','tok-rev','now')",
                        params![worker_session_id, run_id, attempt_id],
                    )?;
                    db.execute(
                        "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                         VALUES(?1,?2,10,1,?3,'now')",
                        params![
                            run_id,
                            attempt_id,
                            json!({"run_id": run_id, "branch": branch, "complete": true, "report": "All good\nVERDICT: APPROVE"}).to_string()
                        ],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        let v = runs
            .verdict(&work, WriterCheck::Excluded, Some(10))
            .unwrap();
        assert_eq!(v.status, RunStatus::Done);
        assert_eq!(v.result_sha, None);
        assert_eq!(v.observed_sha, None);

        // A non-review Run with a commitless receipt must NOT become Done, even
        // if its body mentions "review only" after the opening text.
        let (norm_run, _) = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "norm-1".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo,
                instructions: "implement feature\nNote: not review only".into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap();
        let norm_work = runs.begin(&norm_run.id, TurnMode::Start).unwrap();
        assert!(!norm_work.review_only);
        store
            .write({
                let run_id = norm_work.run.id.clone();
                let worker_session_id = norm_work.run.worker_session_id.clone();
                let branch = norm_work.attempt.branch.clone();
                let attempt_id = norm_work.attempt.id;
                move |db| {
                    db.execute(
                        "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                         VALUES(11,?1,?2,?3,'start','running','authorized','h','b','tok-norm','now')",
                        params![worker_session_id, run_id, attempt_id],
                    )?;
                    db.execute(
                        "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                         VALUES(?1,?2,11,1,?3,'now')",
                        params![
                            run_id,
                            attempt_id,
                            json!({"run_id": run_id, "branch": branch, "complete": true, "report": "No commit"}).to_string()
                        ],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        let v_norm = runs
            .verdict(&norm_work, WriterCheck::Excluded, Some(11))
            .unwrap();
        assert_ne!(v_norm.status, RunStatus::Done);
    }

    #[test]
    fn idempotent_request_id_lookup_runs_before_review_only_guard() {
        let (dir, store, runs) = test_manager();
        let repo = init_git_repo(&dir.path().join("repo"));
        let canonical_repo = canonical_real_path(&repo).unwrap();
        let repo_str = canonical_repo.to_string_lossy().into_owned();
        seed_hub_and_ticket(&store, &repo_str, "t1", 10);

        // Simulate an already-admitted legacy Run whose instructions begin with
        // "Review only" while `review_only = 0` in the ledger.
        let legacy_instructions = "Review only, inspect main";
        store
            .write({
                let repo_str = repo_str.clone();
                move |db| {
                    db.execute(
                        "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('w-legacy','Worker legacy','worker','codex',?1,'p','default','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,review_only,status,created_at,updated_at)
                         VALUES('r-legacy','t1','hub','w-legacy','req-legacy',?1,'codex',?2,'/m','main','base',0,'done','now','now')",
                        params![repo_str, legacy_instructions],
                    )?;
                    Ok(())
                }
            })
            .unwrap();

        let (replayed, created) = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "req-legacy".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo.clone(),
                instructions: legacy_instructions.into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap();
        assert!(!created);
        assert_eq!(replayed.id, "r-legacy");

        // A new request_id with the same directive and review_only=false is still refused.
        let refused = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "req-new-blocked".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo,
                instructions: legacy_instructions.into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap_err();
        assert_eq!(refused.to_string(), REVIEW_ONLY_FLAG_REQUIRED);
    }

    #[cfg(unix)]
    #[test]
    fn unconfirmed_external_git_writes_feed_isolation_and_recovery_clears_after_reboot() {
        use crate::runner::{RunnerConfig, TurnRunner};
        use std::sync::atomic::{AtomicUsize, Ordering};

        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
            fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
        }
        const SIGKILL: i32 = 9;

        fn real_stop_unconfirmed_error() -> std::io::Error {
            for _ in 0..5 {
                let scratch = tempfile::tempdir().unwrap();
                let cmd_pid_file = scratch.path().join("cmd.pid");
                let helper_pid_file = scratch.path().join("helper.pid");
                let proceed_file = scratch.path().join("proceed");
                let mut command = std::process::Command::new("/bin/sh");
                command.args([
                    "-c",
                    &format!(
                        r#"/bin/sh -c 'trap "" TERM; printf "%s\n" "$$" > "{0}.tmp" && mv "{0}.tmp" "{0}"; exec sleep 300' </dev/null >/dev/null 2>&1 &
printf '%s\n' "$$" > "{1}.tmp" && mv "{1}.tmp" "{1}"
while [ ! -f "{2}" ]; do :; done
exit 0"#,
                        helper_pid_file.display(),
                        cmd_pid_file.display(),
                        proceed_file.display(),
                    ),
                ]);
                let ctrl = scratch.path().to_path_buf();
                let reaper = std::thread::spawn(move || {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    let (cmd_pid, helper_pid) = loop {
                        if let (Ok(c), Ok(h)) = (
                            std::fs::read_to_string(ctrl.join("cmd.pid")),
                            std::fs::read_to_string(ctrl.join("helper.pid")),
                        ) {
                            break (
                                c.trim().parse::<i32>().unwrap(),
                                h.trim().parse::<i32>().unwrap(),
                            );
                        }
                        assert!(std::time::Instant::now() < deadline);
                        std::thread::yield_now();
                    };
                    let (tx, rx) = std::sync::mpsc::channel();
                    let waiter = std::thread::spawn(move || {
                        let _ = tx.send(());
                        let mut status = 0;
                        unsafe { waitpid(cmd_pid, &mut status, 0) }
                    });
                    rx.recv().unwrap();
                    std::fs::write(ctrl.join("proceed"), b"go").unwrap();
                    let _ = waiter.join().unwrap();
                    helper_pid
                });
                let result = polyclave_os::cancellable_output(command, scratch.path(), || Ok(()));
                let helper_pid = reaper.join().unwrap();
                let _ = unsafe { kill(helper_pid, SIGKILL) };
                if let Err(err) = result {
                    if polyclave_os::is_stop_unconfirmed(&err) {
                        return err;
                    }
                }
            }
            panic!("could not trigger StopUnconfirmed from cancellable_output");
        }

        let (dir, store, base_runs) = test_manager();
        let repo = init_git_repo(&dir.path().join("repo"));
        let repo_str = repo.to_string_lossy().into_owned();
        seed_hub_and_ticket(&store, &repo_str, "t1", 10);

        let fail_mode = Arc::new(AtomicUsize::new(0));
        // 0 = passthrough, 1 = ordinary IO failure, 2 = StopUnconfirmed
        let mode_hook = fail_mode.clone();
        let hooked_git = Arc::new(base_runs.git.with_git_output(move |mut cmd| {
            match mode_hook.load(Ordering::Acquire) {
                1 => Err(crate::GitError::Io(std::io::Error::other(
                    "ordinary git failure",
                ))),
                2 => Err(crate::GitError::Io(real_stop_unconfirmed_error())),
                _ => Ok(cmd.output()?),
            }
        }));
        let runs = RunManager::new(store.clone(), hooked_git);
        let runner = TurnRunner::new(
            runs.clone(),
            dir.path(),
            "host-new".into(),
            RunnerConfig {
                supervisor: "offline".into(),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: "offline".into(),
                claude: "offline".into(),
                worker_isolation: None,
            },
            |_, _| {},
        )
        .unwrap();

        // 1. Ordinary admit failure does not quarantine.
        fail_mode.store(1, Ordering::Release);
        let err = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "req-admit-ord".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo.clone(),
                instructions: "ordinary".into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap_err();
        assert!(matches!(
            err,
            Error::Invalid("cannot initialize immutable repository baseline")
        ));
        assert!(store.project_live_work(&repo_str).unwrap().is_none());

        // 2. Unconfirmed admit stop creates a persistent isolation record.
        fail_mode.store(2, Ordering::Release);
        let err = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "req-admit-unconf".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo.clone(),
                instructions: "unconfirmed admit".into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap_err();
        assert!(matches!(
            err,
            Error::Invalid("Git admission stop unconfirmed; workspace quarantined")
        ));
        assert!(store.project_live_work(&repo_str).unwrap().is_some());

        // Same-boot recovery must NOT clear it.
        runner.recover().unwrap();
        assert!(store.project_live_work(&repo_str).unwrap().is_some());

        // Post-reboot recovery clears it.
        store
            .write(|db| {
                db.execute("UPDATE turns SET boot_epoch='prior-boot'", [])?;
                Ok(())
            })
            .unwrap();
        runner.recover().unwrap();
        assert!(store.project_live_work(&repo_str).unwrap().is_none());

        // 3. Unconfirmed prepare_attempt stop quarantines the Attempt and sets Run to NeedsReview.
        fail_mode.store(0, Ordering::Release);
        let (run, _) = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "req-prep".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo.clone(),
                instructions: "prepare test".into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap();
        fail_mode.store(2, Ordering::Release);
        let err = runs
            .begin(&run.id, TurnMode::Start)
            .err()
            .expect("expected prepare_attempt stop-unconfirmed error");
        assert!(matches!(
            err,
            Error::Invalid("Git worktree preparation stop unconfirmed; Attempt quarantined")
        ));
        let quarantined = runs.get(&run.id).unwrap();
        assert_eq!(quarantined.status, RunStatus::NeedsReview);
        assert_eq!(quarantined.current_attempt, 1);

        // Even after the Run moves to Failed, project_live_work still retains it.
        fail_mode.store(0, Ordering::Release);
        runs.resolve(&run.id, Resolution::Fail, "move on").unwrap();
        assert_eq!(runs.get(&run.id).unwrap().status, RunStatus::Failed);
        assert!(store.project_live_work(&repo_str).unwrap().is_some());

        // Same-boot recovery leaves it retained; reboot recovery clears it.
        runner.recover().unwrap();
        assert!(store.project_live_work(&repo_str).unwrap().is_some());
        store
            .write(|db| {
                db.execute("UPDATE turns SET boot_epoch='prior-boot'", [])?;
                Ok(())
            })
            .unwrap();
        runner.recover().unwrap();
        assert!(store.project_live_work(&repo_str).unwrap().is_none());

        // 4. Unconfirmed sync_done stop records writer_check='possible' without reverting Done.
        let (run2, _) = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "req-sync".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo.clone(),
                instructions: "sync test".into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap();
        let work2 = runs.begin(&run2.id, TurnMode::Start).unwrap();
        let run2_id = run2.id.clone();
        let aid2 = work2.attempt.id;
        store
            .write(move |db| {
                db.execute("UPDATE attempts SET status='completed' WHERE id=?1", [aid2])?;
                db.execute(
                    "UPDATE runs SET status='done', accepted_attempt_id=?2, result_sha='0123456789abcdef0123456789abcdef01234567' WHERE id=?1",
                    params![run2_id, aid2],
                )?;
                Ok(())
            })
            .unwrap();
        fail_mode.store(2, Ordering::Release);
        runs.sync_verified(&work2.id, "0123456789abcdef0123456789abcdef01234567")
            .unwrap();
        fail_mode.store(0, Ordering::Release);
        assert_eq!(runs.get(&run2.id).unwrap().status, RunStatus::Done);
        assert!(runs.attempt_has_possible_writer(aid2).unwrap());
        assert!(store.project_live_work(&repo_str).unwrap().is_some());

        store
            .write(|db| {
                db.execute("UPDATE turns SET boot_epoch='prior-boot'", [])?;
                Ok(())
            })
            .unwrap();
        runner.recover().unwrap();
        assert!(!runs.attempt_has_possible_writer(aid2).unwrap());
        assert!(store.project_live_work(&repo_str).unwrap().is_none());

        // 5. Unconfirmed retry_pending_result_sync stop records writer_check='possible'
        // on the pending-sync Attempt and clears only after reboot recovery.
        store
            .write({
                let run2_id = run2.id.clone();
                move |db| {
                    db.execute_batch(
                        "CREATE TABLE IF NOT EXISTS pending_result_sync(
                             run_id TEXT PRIMARY KEY,
                             attempt_no INTEGER NOT NULL,
                             sha TEXT NOT NULL
                         );",
                    )?;
                    db.execute(
                        "INSERT OR REPLACE INTO pending_result_sync(run_id, attempt_no, sha)
                         VALUES(?1, 1, '0123456789abcdef0123456789abcdef01234567')",
                        [&run2_id],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        fail_mode.store(2, Ordering::Release);
        runs.retry_pending_result_sync().unwrap();
        fail_mode.store(0, Ordering::Release);
        assert!(runs.attempt_has_possible_writer(aid2).unwrap());
        assert!(store.project_live_work(&repo_str).unwrap().is_some());
        store
            .write(|db| {
                db.execute("UPDATE turns SET boot_epoch='prior-boot'", [])?;
                Ok(())
            })
            .unwrap();
        runner.recover().unwrap();
        assert!(!runs.attempt_has_possible_writer(aid2).unwrap());
        assert!(store.project_live_work(&repo_str).unwrap().is_none());

        // 6. Unconfirmed prepare_revision_attempt stop quarantines the revision Attempt.
        store
            .write({
                let run2_id = run2.id.clone();
                let worker_session = run2.worker_session_id.clone();
                move |db| {
                    db.execute(
                        "UPDATE runs SET result_source='agent', detail=NULL WHERE id=?1",
                        [&run2_id],
                    )?;
                    db.execute(
                        "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,writer_check,started_at,ended_at)
                         VALUES(?1,?2,?3,'start','completed','authorized','host','boot','tok-rev-setup','exit','excluded','now','now')",
                        params![worker_session, run2_id, aid2],
                    )?;
                    let tid = db.last_insert_rowid();
                    db.execute(
                        "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                         VALUES(?1,?2,?3,1,'{\"sha\":\"0123456789abcdef0123456789abcdef01234567\"}','now')",
                        params![run2_id, aid2, tid],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        fail_mode.store(2, Ordering::Release);
        let rev_err = runs
            .begin_revision(&run2.id)
            .err()
            .expect("expected prepare_revision_attempt stop-unconfirmed error");
        fail_mode.store(0, Ordering::Release);
        assert!(matches!(
            rev_err,
            Error::Invalid("Git revision preparation stop unconfirmed; Attempt quarantined")
        ));
        assert!(store.project_live_work(&repo_str).unwrap().is_some());
        store
            .write(|db| {
                db.execute("UPDATE turns SET boot_epoch='prior-boot'", [])?;
                Ok(())
            })
            .unwrap();
        runner.recover().unwrap();
        assert!(store.project_live_work(&repo_str).unwrap().is_none());
    }
}
