//! The user's limit on the disk space of the folders that the host manages
//! (D13, trial).
//!
//! Measured are `worktrees/`, `attempt-build/` and `cache-owners/` (receipts
//! and what waits there for deletion) of the state directory, and the shared
//! Cargo caches in `cargo-target/` of the cache directory. Mirrors, staging,
//! logs, temporary folders and the database are not counted.
//!
//! Measuring walks every file, so only the hourly maintenance pass does it. A
//! dispatch compares the stored total with the current limit: a raised limit
//! applies at once. A dispatch that finds the total over the limit, missing or
//! older than [`MEASUREMENT_VALID_SECS`] asks for a new pass, which the
//! scheduler starts within a minute.

use super::*;
use crate::worktree::{shared_cargo_target_root, BuildReceipt};
use polyclave_store::maintenance::DISK_LIMIT;
use std::{collections::HashSet, fs, io, time::SystemTime};

/// Over the limit, finished build directories go until this share of it is
/// used (trial value).
const TRIM_TO_PERCENT: u64 = 90;
/// An older total refuses nothing (trial value). The hourly pass keeps it far
/// younger unless the daemon was off or every measurement fails.
const MEASUREMENT_VALID_SECS: i64 = 24 * 3600;
const INVALID_LIMIT: &str =
    "disk_limit_bytes must be a whole number of bytes above 0, or null to clear it";

/// Allocated bytes of the managed folders. A file with several names counts
/// once. On Windows the values are file lengths, counted for every name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskUsage {
    /// When the walk started, in Unix seconds.
    pub measured_at: i64,
    pub total_bytes: u64,
    pub worktrees_bytes: u64,
    /// Of `worktrees_bytes`, those of worktrees that the host did not mark and
    /// therefore never removes without the user's approval.
    pub needs_approval_bytes: u64,
    pub attempt_build_bytes: u64,
    pub cache_owners_bytes: u64,
    pub shared_cache_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskLimit {
    /// `None` is no limit.
    pub max_bytes: Option<u64>,
    /// The latest successful measurement under this setting.
    pub usage: Option<DiskUsage>,
    /// Why the latest measurement failed, if it did. `usage` is then older.
    pub failure: Option<String>,
}

fn unix(time: SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(unix)]
fn allocated(meta: &fs::Metadata, seen: &mut HashSet<(u64, u64)>) -> u64 {
    use std::os::unix::fs::MetadataExt;
    if !meta.is_dir() && meta.nlink() > 1 && !seen.insert((meta.dev(), meta.ino())) {
        return 0;
    }
    meta.blocks().saturating_mul(512)
}

#[cfg(not(unix))]
fn allocated(meta: &fs::Metadata, _: &mut HashSet<(u64, u64)>) -> u64 {
    if meta.is_file() {
        meta.len()
    } else {
        0
    }
}

/// `None` for what disappeared, which is normal while the host works.
fn present<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The bytes of `path` and everything below it. Links are not followed.
fn size_of(path: PathBuf, seen: &mut HashSet<(u64, u64)>) -> io::Result<u64> {
    let mut total = 0u64;
    let mut pending = vec![path];
    while let Some(path) = pending.pop() {
        let Some(meta) = present(fs::symlink_metadata(&path))? else {
            continue;
        };
        total = total.saturating_add(allocated(&meta, seen));
        if !meta.is_dir() {
            continue;
        }
        let Some(entries) = present(fs::read_dir(&path))? else {
            continue;
        };
        for entry in entries {
            if let Some(entry) = present(entry)? {
                pending.push(entry.path());
            }
        }
    }
    Ok(total)
}

/// The entries of a managed folder. A link or a file in its place is an error,
/// because what it stands for would not be counted.
fn entries_of(root: &Path) -> io::Result<Vec<PathBuf>> {
    let Some(meta) = present(fs::symlink_metadata(root))? else {
        return Ok(Vec::new());
    };
    if !meta.is_dir() {
        return Err(io::Error::other("not a directory"));
    }
    let Some(entries) = present(fs::read_dir(root))? else {
        return Ok(Vec::new());
    };
    entries.map(|entry| entry.map(|e| e.path())).collect()
}

impl RunManager {
    pub fn disk_limit(&self) -> Result<DiskLimit> {
        self.store.read(|db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='local_run_disk_limit')",
                [],
                |r| r.get(0),
            )?;
            if !exists {
                return Ok(DiskLimit::default());
            }
            let row = db
                .query_row(
                    "SELECT max_bytes,usage_json,failure FROM local_run_disk_limit WHERE id=1",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()?;
            Ok(row.map_or_else(DiskLimit::default, |(max, usage, failure)| DiskLimit {
                max_bytes: u64::try_from(max).ok(),
                // A value that cannot be parsed is unknown.
                usage: usage.and_then(|json| serde_json::from_str(&json).ok()),
                failure,
            }))
        })
    }

    /// Sets or, with `None`, clears the limit. It has a table of its own, so
    /// that an older daemon reads its settings unchanged after a rollback.
    pub fn set_disk_limit(&self, max_bytes: Option<u64>) -> Result<()> {
        let max = max_bytes
            .map(|bytes| {
                i64::try_from(bytes)
                    .ok()
                    .filter(|bytes| *bytes > 0)
                    .ok_or(Error::Invalid(INVALID_LIMIT))
            })
            .transpose()?;
        self.store.write(move |db| {
            db.execute_batch("CREATE TABLE IF NOT EXISTS local_run_disk_limit (id INTEGER PRIMARY KEY CHECK(id=1), max_bytes INTEGER NOT NULL CHECK(max_bytes>0), usage_json TEXT, failure TEXT)")?;
            match max {
                Some(max) => db.execute("INSERT INTO local_run_disk_limit(id,max_bytes) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET max_bytes=excluded.max_bytes", [max])?,
                None => db.execute("DELETE FROM local_run_disk_limit", [])?,
            };
            Ok(())
        })?;
        self.request_disk_measurement();
        Ok(())
    }

    /// Makes the disk pass due now. A failure only delays it to its hour.
    pub(crate) fn request_disk_measurement(&self) {
        if let Err(e) = self.store.request_maintenance(DISK_LIMIT) {
            eprintln!("cannot request a disk measurement: {e}");
        }
    }

    /// Refuses a new Run while the stored total is over the limit. It walks
    /// nothing. Without a usable total nothing is refused: a failing
    /// measurement raises the maintenance notice of the disk pass.
    pub(crate) fn check_disk_limit(&self, now: SystemTime) -> Result<()> {
        let limit = self.disk_limit()?;
        let Some(max) = limit.max_bytes else {
            return Ok(());
        };
        let usage = limit
            .usage
            .filter(|u| unix(now).saturating_sub(u.measured_at) <= MEASUREMENT_VALID_SECS);
        let Some(usage) = usage else {
            eprintln!(
                "disk limit not enforced: no measurement of the last 24 hours ({})",
                limit.failure.as_deref().unwrap_or("none yet")
            );
            self.request_disk_measurement();
            return Ok(());
        };
        if usage.total_bytes <= max {
            return Ok(());
        }
        self.request_disk_measurement();
        let at: String = self.store.read(|db| {
            Ok(db.query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M:%SZ',?1,'unixepoch')",
                [usage.measured_at],
                |r| r.get(0),
            )?)
        })?;
        let failure = limit.failure.map_or_else(String::new, |why| {
            format!(" The latest measurement failed: {why}.")
        });
        Err(Error::Refused(format!(
            "disk limit reached: the host-managed folders used {} bytes at {at}, over the limit of {max} bytes. \
             Held by: worktrees {} bytes (of these {} bytes in worktrees that need approval), \
             build directories {} bytes, cache-owners {} bytes, shared caches {} bytes. \
             A new measurement was requested. Remove worktrees, or raise or clear disk_limit_bytes.{failure}",
            usage.total_bytes,
            usage.worktrees_bytes,
            usage.needs_approval_bytes,
            usage.attempt_build_bytes,
            usage.cache_owners_bytes,
            usage.shared_cache_bytes,
        )))
    }

    /// Walks the managed folders without any scheduling lock. The error names
    /// the folder that could not be read; the total is then unknown.
    fn measure_disk(&self, now: SystemTime) -> std::result::Result<DiskUsage, String> {
        let state = &self.git.root;
        let mut usage = DiskUsage {
            measured_at: unix(now),
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let fail = |folder: &'static str| move |e: io::Error| format!("cannot read {folder}: {e}");
        let (marked, _) = BuildReceipt::worktrees(state).map_err(fail("cache-owners"))?;
        let marked: HashSet<_> = marked.iter().filter_map(|r| r.path().file_name()).collect();
        for path in entries_of(&state.join("worktrees")).map_err(fail("worktrees"))? {
            let approval = path.file_name().is_some_and(|name| !marked.contains(name));
            let bytes = size_of(path, &mut seen).map_err(fail("worktrees"))?;
            usage.worktrees_bytes += bytes;
            if approval {
                usage.needs_approval_bytes += bytes;
            }
        }
        for (label, root, bytes) in [
            (
                "attempt-build",
                state.join("attempt-build"),
                &mut usage.attempt_build_bytes,
            ),
            (
                "cache-owners",
                state.join("cache-owners"),
                &mut usage.cache_owners_bytes,
            ),
            (
                "cargo-target",
                shared_cargo_target_root(&self.cache_dir),
                &mut usage.shared_cache_bytes,
            ),
        ] {
            for path in entries_of(&root).map_err(fail(label))? {
                *bytes += size_of(path, &mut seen).map_err(fail(label))?;
            }
        }
        usage.total_bytes = usage.worktrees_bytes
            + usage.attempt_build_bytes
            + usage.cache_owners_bytes
            + usage.shared_cache_bytes;
        Ok(usage)
    }

    /// Stores what a walk found. A failure keeps the earlier total. Does
    /// nothing if the limit was cleared meanwhile.
    fn store_measurement(&self, result: &std::result::Result<DiskUsage, String>) -> Result<()> {
        let (usage, failure) = match result {
            Ok(usage) => (
                Some(serde_json::to_string(usage).map_err(|_| Error::Invalid("disk usage"))?),
                None,
            ),
            Err(why) => (None, Some(why.clone())),
        };
        self.store.write(move |db| {
            db.execute(
                "UPDATE local_run_disk_limit SET usage_json=COALESCE(?1,usage_json), failure=?2",
                params![usage, failure],
            )?;
            Ok(())
        })
    }

    /// Walks and stores what was found, also a failure.
    fn measure_and_store(&self, now: SystemTime) -> Result<DiskUsage> {
        let measured = self.measure_disk(now);
        self.store_measurement(&measured)?;
        measured.map_err(|why| {
            eprintln!("disk measurement failed: {why}");
            Error::Invalid("disk measurement failed")
        })
    }

    /// The disk pass: measures, and over the limit removes finished build
    /// directories before their 24 hours, oldest first, then measures again.
    /// The user may change the limit at any time, so it is read again after
    /// the walk and before each removal. Tests change it in `before_read`.
    pub(crate) fn enforce_disk_limit(
        &self,
        now: SystemTime,
        boot: &str,
        jobs: Option<&Mutex<crate::runner::Active>>,
        before_read: impl Fn(),
    ) -> Result<BuildDirSweep> {
        if self.disk_limit()?.max_bytes.is_none() {
            return Ok(BuildDirSweep::default());
        }
        let usage = self.measure_and_store(now)?;
        before_read();
        let Some(max) = self.disk_limit()?.max_bytes else {
            return Ok(BuildDirSweep::default());
        };
        if usage.total_bytes <= max {
            return Ok(BuildDirSweep::default());
        }
        let sweep = self.trim_attempt_builds(now, boot, jobs, max, &usage, before_read)?;
        // What was freed may include output written after the walk, so only a
        // new walk knows the total. If it fails, the earlier one stays. A limit
        // cleared meanwhile needs no total.
        if sweep.bytes > 0 && self.disk_limit()?.max_bytes.is_some() {
            self.measure_and_store(SystemTime::now())?;
        }
        Ok(sweep)
    }

    /// Removes finished build directories, oldest first, until what it freed
    /// brings the measured total to 90 % of `max`, or the limit was cleared,
    /// or raised so far that it is met. Output written after the walk can end
    /// this early; the next pass then goes on. Every protection of
    /// [`RunManager::sweep_attempt_builds`] holds except the 24 hours.
    fn trim_attempt_builds(
        &self,
        now: SystemTime,
        boot: &str,
        jobs: Option<&Mutex<crate::runner::Active>>,
        max: u64,
        usage: &DiskUsage,
        before_read: impl Fn(),
    ) -> Result<BuildDirSweep> {
        let target = (u128::from(max) * u128::from(TRIM_TO_PERCENT) / 100) as u64;
        let need = usage.total_bytes.saturating_sub(target);
        let io = |_| Error::Invalid("cannot read the cache registry");
        let _one = self.sweeping.lock().unwrap_or_else(|e| e.into_inner());
        let mut sweep = BuildDirSweep::default();
        let (receipts, _) = BuildReceipt::registered(&self.git.root).map_err(io)?;
        let mut ordered = Vec::new();
        for receipt in receipts {
            let finished: Option<f64> = self.store.read(|db| {
                Ok(db
                    .query_row(
                        "SELECT julianday(updated_at) FROM runs WHERE id=?1",
                        [receipt.run_id()],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten())
            })?;
            ordered.push((finished.unwrap_or(0.0), receipt));
        }
        ordered.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.attempt_no().cmp(&b.1.attempt_no()))
        });
        for (_, receipt) in ordered {
            if sweep.bytes >= need || self.ensure_accepting().is_err() {
                break;
            }
            before_read();
            let Some(current) = self.disk_limit()?.max_bytes else {
                break;
            };
            if current > max && usage.total_bytes.saturating_sub(sweep.bytes) <= current {
                break;
            }
            let (claim, empty) = {
                // The locks of the build directory sweep, in its order.
                let jobs = jobs
                    .map(|jobs| jobs.lock().map_err(|_| Error::Closed))
                    .transpose()?;
                if jobs
                    .as_ref()
                    .is_some_and(|m| m.contains_key(receipt.run_id()))
                {
                    continue;
                }
                let Ok(_guard) = self.gate.try_lock() else {
                    sweep.keep("busy");
                    continue;
                };
                // What is already gone is left to the hourly sweep.
                if !fs::symlink_metadata(receipt.path()).is_ok_and(|m| m.is_dir())
                    || self.build_dir_in_use(&receipt, now, boot, true)?.is_some()
                {
                    continue;
                }
                match receipt.claim() {
                    Ok(empty) => (receipt.into_claim(), empty.is_some()),
                    Err(reason) => {
                        sweep.eligible +=
                            usize::from(matches!(reason, "claim_failed" | "unreadable"));
                        sweep.keep(reason);
                        continue;
                    }
                }
            };
            // Without a file nothing is gained. It goes at once, uncounted:
            // the hourly sweep would count a leftover claim as ineffective.
            if empty {
                match claim.remove(&mut 0) {
                    Ok(()) => sweep.keep("empty"),
                    Err(e) => {
                        eprintln!("build directory retained: {e}");
                        sweep.keep("removal_failed");
                    }
                }
                continue;
            }
            sweep.eligible += 1;
            match claim.remove(&mut sweep.bytes) {
                Ok(()) => sweep.removed += 1,
                Err(e) => {
                    eprintln!("build directory retained: {e}");
                    sweep.keep("removal_failed");
                }
            }
        }
        Ok(sweep)
    }
}
