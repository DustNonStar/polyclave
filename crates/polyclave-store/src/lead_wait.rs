//! What the external lead needs next: one confirmed journal position per
//! project, and the open items among the objects changed after it.
//!
//! The journal only says which objects changed. Items come from their present
//! state, so its payloads, which hold instructions, are never read.
use crate::control_mode::{read_state, repo_cwd_variants, ControlMode};
use crate::{decode_enum, now, Result, Store};
use polyclave_proto::{
    attention::{pr_gate_needs_attention, ticket_needs_attention},
    PrGateStatus, TicketStatus,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;

/// Items of a resync answer; `total` says how many there are.
const RESYNC_LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeadItem {
    /// Latest journal row that brought the item up, 0 if it is gone.
    pub seq: i64,
    pub topic: &'static str,
    pub id: String,
    pub status: String,
    pub ticket_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeadAnswer {
    /// The journal head of the same read as the items.
    pub cursor: i64,
    pub resync: bool,
    pub total: usize,
    pub items: Vec<LeadItem>,
}

/// Journal head and stored position of a check. While both stand still, a
/// further check has nothing to look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeadSeen {
    head: i64,
    position: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LeadCheck {
    /// The project is not in `external_hub` mode at this epoch.
    LostControl,
    Waiting(LeadSeen),
    Answer(LeadAnswer),
}

#[derive(Debug, PartialEq, Eq)]
pub enum LeadAck {
    LostControl,
    PastHead,
    Stored(i64),
}

pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS lead_positions(
           repo_cwd   TEXT PRIMARY KEY,
           seq        INTEGER NOT NULL,
           updated_at TEXT NOT NULL);",
    )?;
    Ok(())
}

fn controls(db: &Connection, repo: &str, epoch: i64) -> Result<bool> {
    let state = read_state(db, repo)?;
    Ok(state.control_mode == ControlMode::ExternalHub && state.control_epoch == epoch)
}

/// Also counts rows that are gone.
fn journal_head(db: &Connection) -> Result<i64> {
    Ok(db.query_row(
        "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='change_log'),0)",
        [],
        |r| r.get(0),
    )?)
}

fn position(db: &Connection, repo: &str) -> Result<Option<i64>> {
    let [canonical, _, _] = repo_cwd_variants(repo)?;
    Ok(db
        .query_row(
            "SELECT seq FROM lead_positions WHERE repo_cwd=?1",
            [canonical],
            |r| r.get(0),
        )
        .optional()?)
}

/// Every stored spelling of the project's path, as a JSON array.
fn spellings(db: &Connection, repo: &str) -> Result<String> {
    let variants = repo_cwd_variants(repo)?;
    let mut statement =
        db.prepare("SELECT repo_cwd FROM tickets UNION SELECT repo_cwd FROM runs")?;
    let mut found = Vec::new();
    for stored in statement.query_map([], |r| r.get::<_, String>(0))? {
        let stored = stored?;
        // An empty path belongs to no project and cannot be resolved.
        if stored.trim().is_empty() {
            continue;
        }
        if variants.contains(&stored) || repo_cwd_variants(&stored)?[0] == variants[0] {
            found.push(stored);
        }
    }
    Ok(serde_json::to_string(&found)?)
}

/// Latest sequence per changed object after `after`.
fn changed(db: &Connection, after: i64) -> Result<HashMap<(String, String), i64>> {
    let mut statement = db.prepare(
        "SELECT topic,entity_id,MAX(seq) FROM change_log
         WHERE seq>?1 AND topic IN ('run','pr_gate','ticket') GROUP BY topic,entity_id",
    )?;
    let rows = statement.query_map([after], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every open item of the project, and whether it is held back: a `done` Run
/// waits while its Ticket still has a pending or running Run.
fn open_items(db: &Connection, repos: &str) -> Result<Vec<(LeadItem, bool)>> {
    let item = |topic, id: String, status: String, ticket_id: String| LeadItem {
        seq: 0,
        topic,
        id,
        status,
        ticket_id,
    };
    let mut out = Vec::new();
    // A resolved Run, or one whose result a gate already merged, is handled.
    let mut runs = db.prepare(
        "SELECT r.id,r.status,r.ticket_id,
                r.status='done' AND EXISTS(SELECT 1 FROM runs s WHERE s.ticket_id=r.ticket_id
                    AND s.status IN ('pending','running'))
         FROM runs r JOIN tickets t ON t.id=r.ticket_id
         WHERE r.repo_cwd IN (SELECT value FROM json_each(?1))
           AND t.status NOT IN ('done','cancelled')
           AND r.status NOT IN ('pending','running') AND r.resolution IS NULL
           AND NOT EXISTS(SELECT 1 FROM pr_gates g WHERE g.ticket_id=r.ticket_id
               AND g.status='merged' AND g.merger_anomaly IS NULL AND g.head_sha=r.result_sha)
         ORDER BY r.rowid",
    )?;
    let mut rows = runs.query([repos])?;
    while let Some(r) = rows.next()? {
        out.push((item("run", r.get(0)?, r.get(1)?, r.get(2)?), r.get(3)?));
    }
    let mut gates = db.prepare(
        "SELECT g.id,g.status,g.ticket_id FROM pr_gates g
         JOIN runs r ON r.id=g.run_id JOIN tickets t ON t.id=g.ticket_id
         WHERE r.repo_cwd IN (SELECT value FROM json_each(?1))
           AND t.status NOT IN ('done','cancelled')
         ORDER BY g.rowid",
    )?;
    let mut rows = gates.query([repos])?;
    while let Some(r) = rows.next()? {
        let status: String = r.get(1)?;
        if pr_gate_needs_attention(decode_enum::<PrGateStatus>(&status)?).is_some() {
            out.push((item("pr_gate", r.get(0)?, status, r.get(2)?), false));
        }
    }
    let mut tickets = db.prepare(
        "SELECT id,status FROM tickets
         WHERE repo_cwd IN (SELECT value FROM json_each(?1)) ORDER BY rowid",
    )?;
    let mut rows = tickets.query([repos])?;
    while let Some(r) = rows.next()? {
        let (id, status): (String, String) = (r.get(0)?, r.get(1)?);
        if ticket_needs_attention(decode_enum::<TicketStatus>(&status)?).is_some() {
            out.push((item("ticket", id.clone(), status, id), false));
        }
    }
    Ok(out)
}

fn check(db: &Connection, repo: &str, epoch: i64, seen: Option<LeadSeen>) -> Result<LeadCheck> {
    if !controls(db, repo, epoch)? {
        return Ok(LeadCheck::LostControl);
    }
    let current = LeadSeen {
        head: journal_head(db)?,
        position: position(db, repo)?,
    };
    if seen == Some(current) {
        return Ok(LeadCheck::Waiting(current));
    }
    let first: Option<i64> = db.query_row("SELECT MIN(seq) FROM change_log", [], |r| r.get(0))?;
    // A position is usable if the journal still holds every row after it.
    let after = current.position.filter(|&at| {
        at == current.head || (at < current.head && first.is_some_and(|first| at >= first - 1))
    });
    let resync = after.is_none();
    // A resync looks up sequences in all that is left of the journal.
    let changed = changed(db, after.unwrap_or(0))?;
    if !resync && changed.is_empty() {
        return Ok(LeadCheck::Waiting(current));
    }
    let seq = |topic: &str, id: &str| changed.get(&(topic.to_owned(), id.to_owned())).copied();
    let mut items = Vec::new();
    for (mut item, held) in open_items(db, &spellings(db, repo)?)? {
        // Only the item's own rows count. A dispatch journals the Ticket, which
        // must not bring up Runs the lead has confirmed.
        let latest = seq(item.topic, &item.id);
        if resync || latest.is_some() {
            item.seq = latest.unwrap_or(0);
            items.push((item, held));
        }
    }
    if !resync && items.iter().all(|(_, held)| *held) {
        return Ok(LeadCheck::Waiting(current));
    }
    let total = items.len();
    if resync {
        // Keep what needs action, then the newest.
        items.sort_by_key(|(item, held)| (*held, std::cmp::Reverse(item.seq)));
        items.truncate(RESYNC_LIMIT);
    }
    let mut items: Vec<_> = items.into_iter().map(|(item, _)| item).collect();
    items.sort_by_key(|item| item.seq);
    Ok(LeadCheck::Answer(LeadAnswer {
        cursor: current.head,
        resync,
        total,
        items,
    }))
}

impl Store {
    /// Reads only. Control, position, journal head and items come from one
    /// snapshot, so nothing falls between the items and the cursor.
    pub fn lead_check(
        &self,
        repo_cwd: &str,
        epoch: i64,
        seen: Option<LeadSeen>,
    ) -> Result<LeadCheck> {
        self.read(|db| {
            let snapshot = db.unchecked_transaction()?;
            check(&snapshot, repo_cwd, epoch, seen)
        })
    }

    /// Moves the position forward only, and never past the journal head.
    pub fn ack_lead_position(&self, repo_cwd: &str, epoch: i64, cursor: i64) -> Result<LeadAck> {
        let repo = repo_cwd.to_owned();
        self.write(move |db| {
            if !controls(db, &repo, epoch)? {
                return Ok(LeadAck::LostControl);
            }
            let head = journal_head(db)?;
            if cursor > head {
                return Ok(LeadAck::PastHead);
            }
            let [canonical, _, _] = repo_cwd_variants(&repo)?;
            // A stored position past the head is unusable, so it is replaced.
            db.execute(
                "INSERT INTO lead_positions(repo_cwd,seq,updated_at) VALUES(?1,?2,?3)
                 ON CONFLICT(repo_cwd) DO UPDATE SET seq=excluded.seq,updated_at=excluded.updated_at
                 WHERE excluded.seq>lead_positions.seq OR lead_positions.seq>?4",
                params![canonical, cursor, now(db)?, head],
            )?;
            Ok(LeadAck::Stored(position(db, &repo)?.unwrap_or(cursor)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_adds_the_position_table_once_and_keeps_its_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        drop(Store::open(&path).unwrap());
        // A ledger written before this table existed.
        Connection::open(&path)
            .unwrap()
            .execute("DROP TABLE lead_positions", [])
            .unwrap();
        let store = Store::open(&path).unwrap();
        let repo = dir.path().to_str().unwrap().to_owned();
        let epoch = store
            .set_project_control_state(&repo, ControlMode::ExternalHub, None, None)
            .unwrap()
            .control_epoch;
        assert_eq!(
            store.ack_lead_position(&repo, epoch, 0).unwrap(),
            LeadAck::Stored(0)
        );
        drop(store);
        let store = Store::open(&path).unwrap();
        let stored = store.read(|db| position(db, &repo)).unwrap();
        assert_eq!(stored, Some(0));
    }
}
