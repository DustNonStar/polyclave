//! An admission reserves one Ticket Run, independently of the active Run cap.
//! The ledger keeps the original request and any proof of execution. Only a
//! proven non-start can return the reservation; retries must acquire it again.
//! Nothing here adjusts remote sender debits or vendor usage.
use super::*;

fn ensure_releases(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS run_ticket_releases(
            run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
            attempt_no INTEGER NOT NULL,
            released_at TEXT NOT NULL,
            reacquired_at TEXT);
         CREATE UNIQUE INDEX IF NOT EXISTS idx_run_ticket_outstanding
            ON run_ticket_releases(run_id) WHERE reacquired_at IS NULL;",
    )?;
    Ok(())
}

/// The direct scheduler may explicitly repeat Start only for a returned
/// reservation with no Attempt. An admission-key replay still never schedules.
pub(super) fn can_restart(db: &Connection, id: &str) -> Result<bool> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='run_ticket_releases')",
        [], |r| r.get(0),
    )?;
    Ok(exists
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM run_ticket_releases
         WHERE run_id=?1 AND attempt_no=0 AND reacquired_at IS NULL)",
            [id],
            |r| r.get::<_, bool>(0),
        )?)
}

/// Called in the writer transaction that reactivates a non-occupying Run.
/// An unavailable Ticket rolls back the marker and all Attempt changes.
pub(super) fn reacquire(db: &Connection, run: &RunDto) -> Result<()> {
    ensure_releases(db)?;
    if db.execute(
        "UPDATE run_ticket_releases SET reacquired_at=?2
         WHERE run_id=?1 AND reacquired_at IS NULL",
        params![run.id, now(db)?],
    )? == 1
    {
        reserve_ticket(db, &run.ticket_id, &run.repo_cwd)?;
        change(
            db,
            ChangeTopic::Ticket,
            &run.ticket_id,
            &ticket_state(db, &run.ticket_id)?,
        )?;
    }
    Ok(())
}

/// Called only after interrupting the matching generation, in that same
/// transaction. A failed later Attempt cannot refund a previous execution.
/// NULL end reasons and writer checks are unknown, not proof of non-execution.
pub(crate) fn release_unstarted(db: &Connection, run: &RunDto) -> Result<()> {
    if run.status != RunStatus::Interrupted
        || run.result_sha.is_some()
        || run.observed_sha.is_some()
        || run.accepted_attempt_id.is_some()
    {
        return Ok(());
    }
    ensure_releases(db)?;
    let inserted = db.execute(
        "INSERT INTO run_ticket_releases(run_id,attempt_no,released_at)
         SELECT ?1,?2,?3
         WHERE NOT EXISTS (SELECT 1 FROM results WHERE run_id=?1)
           AND NOT EXISTS (SELECT 1 FROM turns WHERE run_id=?1
              AND (status='running' OR end_reason IS NOT 'never_started' OR writer_check IS NOT 'excluded'))
         ON CONFLICT DO NOTHING",
        params![run.id, run.current_attempt, now(db)?],
    )?;
    if inserted == 1 {
        if db.execute(
            "UPDATE tickets SET runs_used=runs_used-1 WHERE id=?1 AND runs_used>0",
            [&run.ticket_id],
        )? != 1
        {
            return Err(Error::ConflictError);
        }
        db.execute(
            "UPDATE tickets SET status='active',blocked_reason=NULL,updated_at=?2
             WHERE id=?1 AND status='blocked_on_user' AND blocked_reason='budget'
               AND runs_used<max_runs",
            params![run.ticket_id, now(db)?],
        )?;
        change(
            db,
            ChangeTopic::Ticket,
            &run.ticket_id,
            &ticket_state(db, &run.ticket_id)?,
        )?;
    }
    Ok(())
}

/// Before begin, only the original attempt-zero reservation can be unwound.
/// If a competing start won, leave its generation and evidence alone.
pub(crate) fn interrupt_pending(db: &Connection, id: &str, detail: &str) -> Result<()> {
    let changed = db.execute(
        "UPDATE runs SET status='interrupted',detail=?2,updated_at=?3
         WHERE id=?1 AND status IN ('pending','running') AND current_attempt=0
           AND NOT EXISTS (SELECT 1 FROM attempts WHERE run_id=?1)
           AND NOT EXISTS (SELECT 1 FROM turns WHERE run_id=?1)",
        params![id, detail, now(db)?],
    )?;
    if changed == 1 {
        let run = load_run(db, id)?;
        release_unstarted(db, &run)?;
        change(db, ChangeTopic::Run, id, &run)?;
    }
    Ok(())
}
