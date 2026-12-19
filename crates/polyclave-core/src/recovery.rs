//! Crash recovery never restarts a Worker or discards release evidence early.
use crate::{
    runner::{remove, remove_dir, TurnRunner},
    runs::{change, load_run, reservation, Result},
};
use polyclave_os::{exclude_old_supervisor, hard_stop_excludes_writers, ProcessIdentity};
use polyclave_proto::{AttemptStatus, ChangeTopic, EndReason, WriterCheck};
use polyclave_store::{now, Error};

struct Stale {
    id: i64,
    run: Option<String>,
    attempt: Option<i64>,
    boot: String,
    pid: Option<String>,
    started: Option<String>,
    writer_check: Option<String>,
}

impl TurnRunner {
    /// Consume persisted Hub turn and one-shot stop-unknown handoffs from
    /// SQLite, clearing records (and any linked settled Hub turn
    /// `writer_check='possible'`) only after confirming the process is gone
    /// (different boot epoch or `exclude_old_supervisor` succeeds). Never holds
    /// a DB lock across OS exclusion checks.
    pub fn sweep_stop_unknown(&self) -> Result<usize> {
        let pending = self.runs.store.pending_stop_unknown()?;
        let mut cleared = 0usize;
        for row in pending {
            let confirmed_gone = if !self.boot.is_empty()
                && !row.boot_epoch.is_empty()
                && row.boot_epoch != self.boot
            {
                true
            } else if !self.boot.is_empty() && row.boot_epoch == self.boot {
                match (&row.os_proc_id, &row.proc_started_at) {
                    (Some(pid), Some(started)) if !started.is_empty() => pid
                        .parse::<u32>()
                        .ok()
                        .filter(|p| *p > 0 && *p <= i32::MAX as u32)
                        .is_some_and(|pid| {
                            exclude_old_supervisor(&ProcessIdentity {
                                pid,
                                started_at: started.clone(),
                            })
                            .is_ok()
                        }),
                    _ => false,
                }
            } else {
                false
            };
            if confirmed_gone && self.runs.store.clear_stop_unknown(row.id, true)? {
                cleared += 1;
            }
        }
        Ok(cleared)
    }

    pub fn recover(&self) -> Result<usize> {
        let stale = self.runs.store.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id,run_id,attempt_id,boot_epoch,os_proc_id,proc_started_at,writer_check
                FROM turns WHERE status='running' AND host_instance_id!=?1 ORDER BY id DESC",
            )?;
            let rows = stmt
                .query_map([&self.host], |r| {
                    Ok(Stale {
                        id: r.get(0)?,
                        run: r.get(1)?,
                        attempt: r.get(2)?,
                        boot: r.get(3)?,
                        pid: r.get(4)?,
                        started: r.get(5)?,
                        writer_check: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        for old in &stale {
            let same_boot = old.boot == self.boot;
            // An inconclusive lookup must isolate this Attempt, not fail
            // startup for every unrelated project. Never signal a partial ID.
            let supervisor_excluded = !old.boot.is_empty()
                && (!same_boot
                    || match (&old.pid, &old.started) {
                        (None, None) => true,
                        (Some(pid), Some(started)) if !started.is_empty() => pid
                            .parse::<u32>()
                            .ok()
                            .filter(|p| *p > 0 && *p <= i32::MAX as u32)
                            .is_some_and(|pid| {
                                exclude_old_supervisor(&ProcessIdentity {
                                    pid,
                                    started_at: started.clone(),
                                })
                                .is_ok()
                            }),
                        _ => false,
                    });
            let already_possible = old.writer_check.as_deref() == Some("possible");
            let (end, writer) = if already_possible && (old.boot.is_empty() || same_boot) {
                (EndReason::HostLost, WriterCheck::Possible)
            } else {
                match self.release_present(old.id) {
                    Ok(false) if supervisor_excluded && !already_possible => {
                        (EndReason::NeverStarted, WriterCheck::Excluded)
                    }
                    Ok(true) | Ok(false)
                        if supervisor_excluded && (!same_boot || hard_stop_excludes_writers()) =>
                    {
                        (EndReason::HostLost, WriterCheck::Excluded)
                    }
                    _ => (EndReason::HostLost, WriterCheck::Possible),
                }
            };
            let work = match (&old.run, old.attempt) {
                (Some(run), Some(attempt)) => Some(self.runs.old_work(run, attempt)?),
                _ => None,
            };
            let run = self.settle(old.id, work.as_ref(), end, writer, None, None)?;
            if let (Some(work), Some(run)) = (&work, &run) {
                if let Some(sha) = &run.result_sha {
                    self.runs.sync_verified(&work.id, sha)?;
                }
            }
        }
        // Clear settled isolation records only when recovery can prove the
        // old writer is gone (a non-empty boot_epoch from an earlier boot).
        // Same-boot and unknown-boot records stay 'possible' so quarantined
        // workspaces remain retained until recovery confirms the writer exited.
        if !self.boot.is_empty() {
            let current_boot = self.boot.clone();
            self.runs.store.write(move |db| {
                let mut stmt = db.prepare(
                    "SELECT id FROM turns
                     WHERE status != 'running'
                       AND writer_check = 'possible'
                       AND boot_epoch != ''
                       AND boot_epoch != ?1
                     ORDER BY id ASC",
                )?;
                let ids = stmt
                    .query_map([&current_boot], |r| r.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for id in ids {
                    let changed = db.execute(
                        "UPDATE turns SET writer_check = 'excluded'
                         WHERE id = ?1 AND status != 'running' AND writer_check = 'possible'",
                        [id],
                    )?;
                    if changed > 0 {
                        change(
                            db,
                            ChangeTopic::Turn,
                            &id.to_string(),
                            &crate::runner::load_turn(db, id)?,
                        )?;
                    }
                }
                Ok(())
            })?;
        }
        // A persisted admission is not permission to replay a Worker on startup.
        self.runs.store.write(|db| {
            let mut q = db.prepare(
                "SELECT id FROM runs WHERE status IN ('pending','running') AND current_attempt=0",
            )?;
            let ids = q
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for id in ids {
                reservation::interrupt_pending(
                    db,
                    &id,
                    "host stopped before dispatch; safe to retry",
                )?;
            }
            Ok(())
        })?;
        let zombies = self.runs.store.read(|db| {
            let mut q = db.prepare(
                "SELECT id, current_attempt FROM runs r
                 WHERE r.status='running'
                 AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.run_id=r.id AND t.status='running')",
            )?;
            let rows = q
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        for (id, attempt_no) in zombies {
            if attempt_no != 0 {
                let attempt_id = self.runs.store.read(|db| {
                    Ok(db.query_row(
                        "SELECT id FROM attempts WHERE run_id=?1 AND attempt_no=?2",
                        rusqlite::params![&id, attempt_no],
                        |r| r.get::<_, i64>(0),
                    )?)
                })?;
                let work = self.runs.old_work(&id, attempt_id)?;
                if work.attempt.status == AttemptStatus::Prepared
                    && !self.runs.attempt_has_turn(attempt_id)?
                {
                    self.runs.interrupt_unstarted_attempt(work.attempt)?;
                    continue;
                }
                let writer = self
                    .runs
                    .last_writer_check(attempt_id)?
                    .unwrap_or(WriterCheck::Possible);
                let verdict = self.runs.verdict(&work, writer, None)?;
                let rid = id.clone();
                let sync_sha = verdict.result_sha.clone();
                self.runs.store.write(move |db| {
                    let stamp = now(db)?;
                    let end_status = if writer == WriterCheck::Possible {
                        "cancelled"
                    } else if verdict.status == polyclave_proto::RunStatus::Done {
                        "completed"
                    } else {
                        "interrupted"
                    };
                    db.execute(
                        "UPDATE attempts SET status=?2,ended_at=COALESCE(ended_at,?3) WHERE id=?1",
                        rusqlite::params![attempt_id, end_status, stamp],
                    )?;
                    change(
                        db,
                        ChangeTopic::Attempt,
                        &attempt_id.to_string(),
                        &crate::runs::load_attempt(db, attempt_id)?,
                    )?;
                    let accepted = if verdict.status == polyclave_proto::RunStatus::Done {
                        Some(attempt_id)
                    } else {
                        None
                    };
                    let source = accepted.map(|_| "agent");
                    db.execute(
                        "UPDATE runs SET status=?2,detail=?3,result_sha=?4,observed_sha=?5,
                         accepted_attempt_id=?6,result_source=?7,updated_at=?8 WHERE id=?1",
                        rusqlite::params![
                            rid,
                            polyclave_store::enum_value(verdict.status)?,
                            verdict.detail,
                            verdict.result_sha,
                            verdict.observed_sha,
                            accepted,
                            source,
                            stamp,
                        ],
                    )?;
                    if let Some(sha) = &verdict.result_sha {
                        polyclave_store::Store::record_run_memory(
                            db,
                            &rid,
                            &work.run.repo_cwd,
                            "Host verified the result",
                            Some(sha),
                        )?;
                    }
                    crate::runs::record_settlement(db, &load_run(db, &rid)?)
                })?;
                if let Some(sha) = sync_sha {
                    self.runs.sync_verified(&work.id, &sha)?;
                }
            }
        }
        let current = self.runs.store.read(|db| {
            let mut q = db.prepare("SELECT id FROM turns WHERE status='running'")?;
            let ids = q
                .query_map([], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
            Ok(ids)
        })?;
        // Do not erase any release or MCP evidence until every old turn has
        // been classified. Only files with typed, managed names are removed.
        for entry in std::fs::read_dir(self.state.join("tmp"))
            .map_err(|_| Error::Invalid("cannot open temporary directory"))?
        {
            let entry =
                entry.map_err(|_| Error::Invalid("cannot enumerate temporary directory"))?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let id = name
                .strip_prefix("turn-")
                .and_then(|s| s.strip_suffix(".released"))
                .or_else(|| {
                    name.strip_prefix("mcp-turn-")
                        .and_then(|s| s.strip_suffix(".json"))
                })
                .or_else(|| {
                    name.strip_prefix("dsh-patch-turn-")
                        .and_then(|s| s.strip_suffix(".yml"))
                })
                .or_else(|| name.strip_prefix("worker-"));
            if id
                .and_then(|n| n.parse::<i64>().ok())
                .is_some_and(|id| id >= 0 && !current.contains(&id))
            {
                let path = entry.path();
                if name.ends_with(".released") && !entry.file_type().is_ok_and(|ty| ty.is_file()) {
                    // An unexpected directory is not a host release marker.
                    continue;
                }
                if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir()) {
                    remove_dir(&path)?;
                } else {
                    remove(&path)?;
                }
            }
        }
        if let Err(err) = self.runs.retry_pending_result_sync() {
            eprintln!("verified result pullback deferred: {err}");
        }
        self.sweep_stop_unknown()?;
        Ok(stale.len())
    }
}
