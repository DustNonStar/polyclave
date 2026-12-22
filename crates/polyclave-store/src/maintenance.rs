//! The latest pass of each periodic maintenance job: one row per job, no history.
//!
//! No row means the job never ran. `finished_at IS NULL` means a pass started
//! and did not finish. A finished pass with NULL counts failed: its values are
//! unknown, which is not zero. Otherwise `eligible` and `effect` tell work with
//! effect, no eligible work and eligible work without effect apart. Times are
//! Unix seconds; `due_at` is when the next pass may start.
//!
//! A raised or closed notice is journalled under [`ChangeTopic::Notification`]
//! with the job name as entity. A topic of its own would stop an older daemon,
//! after a rollback, from reading the journal at all.
use crate::{Result, Store};
use polyclave_proto::ChangeTopic;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

pub const BUILD_CACHE_SWEEP: &str = "build_cache_sweep";
pub const WORKTREE_RECLAIM: &str = "worktree_reclaim";
pub const DISK_LIMIT: &str = "disk_limit";

/// This many consecutive passes without a demonstrated effect need attention
/// (trial value, D43 §8).
pub const MAINTENANCE_NOTICE_AFTER: u32 = 2;

/// `reason` of a pass that could not report its values.
const FAILED: &str = "failed";

/// What a pass that ran to its end measured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaintenanceResult {
    /// Objects the pass should have handled. Protected ones are not eligible.
    pub eligible: u64,
    pub done: u64,
    /// The job's own reading of what it achieved, in the job's unit.
    pub effect: u64,
    /// Why objects were left, as `category=count` pairs. Metadata only.
    pub reason: Option<String>,
    /// The pass did not look at everything.
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaintenanceJob {
    pub due_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub eligible: Option<u64>,
    pub done: Option<u64>,
    pub effect: Option<u64>,
    pub unit: String,
    /// Of the last finished pass.
    pub reason: Option<String>,
    /// Consecutive passes without a demonstrated effect.
    pub ineffective: u32,
}

impl MaintenanceJob {
    /// The state that needs attention, from the second consecutive pass without
    /// an effect until one has an effect.
    pub fn notice(&self) -> Option<&'static str> {
        (self.ineffective >= MAINTENANCE_NOTICE_AFTER).then(|| {
            if self.reason.as_deref() == Some(FAILED) {
                "failing"
            } else {
                "ineffective"
            }
        })
    }
}

pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS maintenance_jobs(
           job         TEXT PRIMARY KEY,
           due_at      INTEGER NOT NULL,
           started_at  INTEGER,
           finished_at INTEGER,
           eligible    INTEGER,
           done        INTEGER,
           effect      INTEGER,
           unit        TEXT NOT NULL,
           reason      TEXT,
           ineffective INTEGER NOT NULL DEFAULT 0);",
    )?;
    Ok(())
}

fn load(db: &Connection, job: &str) -> Result<Option<MaintenanceJob>> {
    let count = |row: &rusqlite::Row<'_>, i| {
        row.get::<_, Option<i64>>(i)
            .map(|v| v.and_then(|v| u64::try_from(v).ok()))
    };
    Ok(db
        .query_row(
            "SELECT due_at,started_at,finished_at,eligible,done,effect,unit,reason,ineffective
             FROM maintenance_jobs WHERE job=?1",
            [job],
            |row| {
                Ok(MaintenanceJob {
                    due_at: row.get(0)?,
                    started_at: row.get(1)?,
                    finished_at: row.get(2)?,
                    eligible: count(row, 3)?,
                    done: count(row, 4)?,
                    effect: count(row, 5)?,
                    unit: row.get(6)?,
                    reason: row.get(7)?,
                    ineffective: row.get(8)?,
                })
            },
        )
        .optional()?)
}

/// The consecutive count after a pass. A failed pass adds one, so that a job
/// that always fails becomes visible. Without an effect, a pass that did not
/// look at everything says nothing, and a complete one with nothing eligible
/// shows that nothing is stuck.
fn ineffective_after(previous: Option<&MaintenanceJob>, result: Option<&MaintenanceResult>) -> u32 {
    let count = previous.map_or(0, |p| p.ineffective);
    match result {
        None => count.saturating_add(1),
        Some(r) if r.effect > 0 => 0,
        Some(r) if r.partial => count,
        Some(r) if r.eligible > 0 => count.saturating_add(1),
        Some(_) => 0,
    }
}

/// Journals a notice that the write in progress raised or closed.
fn journal_notice(db: &Connection, job: &str, previous: Option<&MaintenanceJob>) -> Result<()> {
    let raised = previous.is_some_and(|p| p.notice().is_some());
    let notice = load(db, job)?.and_then(|row| row.notice());
    if notice.is_some() != raised {
        // A push notification words the statuses of the build cache sweep only.
        // Another job names itself, so that it is not reported as that sweep.
        let status = match notice {
            Some(notice) if job != BUILD_CACHE_SWEEP => format!("{job}:{notice}"),
            notice => notice.unwrap_or("recovered").to_owned(),
        };
        let payload = json!({ "status": status });
        Store::append_change(db, ChangeTopic::Notification, job, &payload)?;
    }
    Ok(())
}

impl Store {
    pub fn maintenance_job(&self, job: &str) -> Result<Option<MaintenanceJob>> {
        self.read(|db| load(db, job))
    }

    /// Makes a job that is not running due at once. A job without a row is
    /// due already.
    pub fn request_maintenance(&self, job: &'static str) -> Result<()> {
        self.write(move |db| {
            db.execute(
                "UPDATE maintenance_jobs SET due_at=0 WHERE job=?1 AND finished_at IS NOT NULL",
                [job],
            )?;
            Ok(())
        })
    }

    /// Records that a pass starts. Until it finishes, the job is due again at
    /// `retry_at`. A pass before it that never finished, for example because it
    /// ended the process, counts as failed.
    pub fn start_maintenance(
        &self,
        job: &'static str,
        unit: &'static str,
        now: i64,
        retry_at: i64,
    ) -> Result<()> {
        self.write(move |db| {
            let previous = load(db, job)?;
            db.execute(
                "INSERT INTO maintenance_jobs(job,due_at,started_at,unit) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(job) DO UPDATE SET due_at=?2, started_at=?3, unit=?4,
                   finished_at=NULL, eligible=NULL, done=NULL, effect=NULL",
                params![job, retry_at, now, unit],
            )?;
            if previous.as_ref().is_some_and(|p| p.finished_at.is_none()) {
                db.execute(
                    "UPDATE maintenance_jobs SET ineffective=ineffective+1, reason=?2 WHERE job=?1",
                    params![job, FAILED],
                )?;
                journal_notice(db, job, previous.as_ref())?;
            }
            Ok(())
        })
    }

    /// Records the end of the started pass. `None` is a failed pass. The same
    /// write journals a raised or closed notice, so each is sent once.
    pub fn finish_maintenance(
        &self,
        job: &'static str,
        now: i64,
        due_at: i64,
        result: Option<MaintenanceResult>,
    ) -> Result<()> {
        self.write(move |db| {
            let previous = load(db, job)?;
            let ineffective = ineffective_after(previous.as_ref(), result.as_ref());
            let known = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
            db.execute(
                "UPDATE maintenance_jobs SET due_at=?2, finished_at=?3, eligible=?4, done=?5,
                   effect=?6, reason=?7, ineffective=?8 WHERE job=?1",
                params![
                    job,
                    due_at,
                    now,
                    result.as_ref().map(|r| known(r.eligible)),
                    result.as_ref().map(|r| known(r.done)),
                    result.as_ref().map(|r| known(r.effect)),
                    result.map_or_else(|| Some(FAILED.to_owned()), |r| r.reason),
                    ineffective,
                ],
            )?;
            journal_notice(db, job, previous.as_ref())?;
            Ok(())
        })
    }
}
