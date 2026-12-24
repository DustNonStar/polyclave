use crate::{Error, Result, Store};
use polyclave_proto::ChangeTopic;
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveWork {
    Run(String),
    HubTurn(i64),
    ManagerTurn(i64),
    OtherTurn(i64),
    Dispatch(String),
    Attempt(i64),
    RemoteDispatch(String),
    PrGate(String),
    Council(String),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeletedProject {
    pub run_ids: Vec<String>,
    pub session_ids: Vec<String>,
    pub worktree_paths: Vec<String>,
}

// While files are outstanding there is no longer a session row to own new
// objects. Fence even independent repo-keyed writes (settings, history, etc.).
// Foreign keys protect children keyed by old session/run/turn IDs.
pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS project_deletions(
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             repo_cwd TEXT NOT NULL UNIQUE,
             inventory TEXT
         );",
    )?;
    for table in [
        "sessions",
        "runs",
        "tickets",
        "councils",
        "admission_policies",
        "project_control_state",
        "lead_positions",
        "hidden_projects",
        "project_settings",
        "project_branch_cleanups",
        "merge_branch_cleanups",
        "memory_items",
        "stage_authorizations",
    ] {
        // Older, partially upgraded ledgers can lack a project table.
        if !db.table_exists(None, table)? {
            continue;
        }
        let memory = table == "memory_items";
        let scoped = if memory {
            "NEW.scope != 'global' AND"
        } else {
            ""
        };
        let update = if memory {
            "UPDATE OF repo_cwd,scope"
        } else {
            "UPDATE OF repo_cwd"
        };
        for (suffix, event) in [("insert", "INSERT"), ("update", update)] {
            db.execute_batch(&format!(
                "CREATE TRIGGER IF NOT EXISTS pd_{table}_{suffix} BEFORE {event} ON {table}
                 WHEN {scoped} EXISTS(SELECT 1 FROM project_deletions WHERE repo_cwd=NEW.repo_cwd)
                 BEGIN SELECT RAISE(ABORT, 'project deletion fence'); END;"
            ))?;
        }
    }
    crate::stage2::upgrade_remote_stage_fence(db)
}

fn live_work(db: &Connection, repo: &str) -> Result<Option<LiveWork>> {
    let run = db
        .query_row(
            "SELECT id FROM runs WHERE repo_cwd=?1 AND status IN ('pending','running') LIMIT 1",
            [repo],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = run {
        return Ok(Some(LiveWork::Run(id)));
    }
    // Include both prepared claims and authorized turns. A terminal parent
    // Run is not proof that a Worker, consult, correction or external Git
    // write has drained. Retain the project while any generation still has
    // writer_check='possible' that recovery has not cleared, regardless of
    // the current Run's status.
    let turn = db
        .query_row(
            "SELECT t.id,t.mode FROM turns t LEFT JOIN sessions s ON s.id=t.session_id
         LEFT JOIN runs r ON r.id=t.run_id
         WHERE (s.repo_cwd=?1 OR r.repo_cwd=?1)
           AND (t.status='running' OR t.writer_check='possible')
         LIMIT 1",
            [repo],
            |row| Ok((row.get(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((id, mode)) = turn {
        return Ok(Some(match mode.as_str() {
            "hub" => LiveWork::HubTurn(id),
            "manager" => LiveWork::ManagerTurn(id),
            _ => LiveWork::OtherTurn(id),
        }));
    }
    let stop_unknown = db
        .query_row(
            "SELECT id, source, turn_id FROM stop_unknown_processes
             WHERE repo_cwd=?1 AND cleared_at IS NULL
             LIMIT 1",
            [repo],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((id, source, turn_id)) = stop_unknown {
        return Ok(Some(match (source.as_str(), turn_id) {
            ("hub_turn", Some(tid)) => LiveWork::HubTurn(tid),
            _ => LiveWork::OtherTurn(id),
        }));
    }
    let attempt = db
        .query_row(
            "SELECT a.id FROM attempts a JOIN runs r ON r.id=a.run_id
         WHERE r.repo_cwd=?1 AND a.status IN ('prepared','running') LIMIT 1",
            [repo],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = attempt {
        return Ok(Some(LiveWork::Attempt(id)));
    }
    let remote = db
        .query_row(
            "SELECT d.request_id FROM remote_dispatches d
         LEFT JOIN sessions s ON s.id=d.hub_session_id LEFT JOIN tickets k ON k.id=d.ticket_id
         WHERE (s.repo_cwd=?1 OR k.repo_cwd=?1) AND d.outcome='reserved' LIMIT 1",
            [repo],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = remote {
        return Ok(Some(LiveWork::RemoteDispatch(id)));
    }
    let gate = db
        .query_row(
            "SELECT g.id FROM pr_gates g JOIN runs r ON r.id=g.run_id
         WHERE r.repo_cwd=?1 AND g.status NOT IN ('merged','escalated','failed') LIMIT 1",
            [repo],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = gate {
        return Ok(Some(LiveWork::PrGate(id)));
    }
    Ok(db.query_row(
        "SELECT id FROM councils WHERE repo_cwd=?1 AND status IN ('running','awaiting_user') LIMIT 1",
        [repo], |row| row.get(0)
    ).optional()?.map(LiveWork::Council))
}

fn strings(db: &Connection, sql: &str, repo: &str) -> Result<Vec<String>> {
    let mut statement = db.prepare(sql)?;
    let rows = statement.query_map([repo], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Store {
    pub fn project_live_work(&self, repo_cwd: &str) -> Result<Option<LiveWork>> {
        self.read(|db| live_work(db, repo_cwd))
    }

    pub fn delete_project(&self, repo_cwd: &str) -> Result<DeletedProject> {
        self.delete_inner(repo_cwd, None)
            .map(|(_, deleted)| deleted)
    }

    /// Owner-only delete/retry. The caller holds the dispatch registry lock
    /// across this short write, not during filesystem cleanup.
    pub fn begin_project_cleanup(
        &self,
        repo_cwd: &str,
        dispatches: Vec<String>,
    ) -> Result<(i64, DeletedProject)> {
        self.delete_inner(repo_cwd, Some(dispatches))
    }

    /// A late completion must never release a later deletion of the same cwd.
    pub fn finish_project_cleanup(&self, id: i64) -> Result<()> {
        self.write(move |db| {
            if db.execute(
                "UPDATE project_deletions SET inventory=NULL WHERE id=?1 AND inventory IS NOT NULL",
                [id],
            )? != 1
            {
                return Err(Error::ConflictError);
            }
            Ok(())
        })
    }

    fn delete_inner(
        &self,
        repo_cwd: &str,
        dispatches: Option<Vec<String>>,
    ) -> Result<(i64, DeletedProject)> {
        let repo = repo_cwd.to_owned();
        self.write(move |db| {
            if dispatches.is_some() {
                if let Some((id, inventory)) = db.query_row(
                    "SELECT id,inventory FROM project_deletions WHERE repo_cwd=?1 AND inventory IS NOT NULL",
                    [&repo], |row| Ok((row.get(0)?, row.get::<_, String>(1)?))
                ).optional()? {
                    return Ok((id, serde_json::from_str(&inventory)?));
                }
            }
            let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM runs WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM tickets WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM councils WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM hidden_projects WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM project_settings WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM project_control_state WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM admission_policies WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM project_branch_cleanups WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM merge_branch_cleanups WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM memory_items WHERE repo_cwd=?1 AND scope IN ('project','run'))", [&repo], |row| row.get(0))?;
            if !exists { return Err(Error::NotFound); }
            if let Some(work) = live_work(db, &repo)? { return Err(Error::ProjectLiveWork(work)); }
            let deleted = DeletedProject {
                run_ids: strings(db, "SELECT id FROM runs WHERE repo_cwd=?1 ORDER BY id", &repo)?,
                session_ids: strings(db, "SELECT id FROM sessions WHERE repo_cwd=?1 ORDER BY id", &repo)?,
                worktree_paths: strings(db, "SELECT a.worktree_path FROM attempts a JOIN runs r ON r.id=a.run_id WHERE r.repo_cwd=?1 ORDER BY a.id", &repo)?,
            };
            if let Some(id) = dispatches.into_iter().flatten().find(|id| deleted.session_ids.contains(id)) {
                return Err(Error::ProjectLiveWork(LiveWork::Dispatch(id)));
            }
            // Snapshot exact pre-existing violations, not just their count.
            // A new reference must still veto this transaction even if it also
            // removed a different, historically broken child.
            db.execute_batch("CREATE TEMP TABLE pd_old_fk AS SELECT * FROM pragma_foreign_key_check;")?;
            db.execute_batch("PRAGMA defer_foreign_keys=ON; CREATE TEMP TABLE pd_sessions AS SELECT id FROM sessions WHERE 0; CREATE TEMP TABLE pd_runs AS SELECT id FROM runs WHERE 0; CREATE TEMP TABLE pd_tickets AS SELECT id FROM tickets WHERE 0; CREATE TEMP TABLE pd_attempts AS SELECT id FROM attempts WHERE 0; CREATE TEMP TABLE pd_turns AS SELECT id FROM turns WHERE 0; CREATE TEMP TABLE pd_messages AS SELECT id FROM messages WHERE 0; CREATE TEMP TABLE pd_gates AS SELECT id FROM pr_gates WHERE 0; CREATE TEMP TABLE pd_councils AS SELECT id FROM councils WHERE 0; CREATE TEMP TABLE pd_memory AS SELECT id FROM memory_items WHERE 0;")?;
            for (table, sql) in [
                ("pd_sessions", "SELECT id FROM sessions WHERE repo_cwd=?1"),
                ("pd_runs", "SELECT id FROM runs WHERE repo_cwd=?1"),
                ("pd_tickets", "SELECT id FROM tickets WHERE repo_cwd=?1"),
                ("pd_attempts", "SELECT id FROM attempts WHERE run_id IN (SELECT id FROM pd_runs) AND ?1 IS NOT NULL"),
                ("pd_turns", "SELECT id FROM turns WHERE (session_id IN (SELECT id FROM pd_sessions) OR run_id IN (SELECT id FROM pd_runs)) AND ?1 IS NOT NULL"),
                ("pd_messages", "SELECT id FROM messages WHERE session_id IN (SELECT id FROM pd_sessions) AND ?1 IS NOT NULL"),
                ("pd_gates", "SELECT id FROM pr_gates WHERE run_id IN (SELECT id FROM pd_runs) AND ?1 IS NOT NULL"),
                ("pd_councils", "SELECT id FROM councils WHERE repo_cwd=?1"),
                ("pd_memory", "SELECT id FROM memory_items WHERE scope IN ('project','run') AND repo_cwd=?1"),
            ] {
                db.execute(&format!("INSERT INTO {table} {sql}"), [&repo])?;
            }
            let cross: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM memory_items WHERE scope!='global' AND repo_cwd != ?1 AND (source_run_id IN (SELECT id FROM pd_runs) OR source_turn_id IN (SELECT id FROM pd_turns) OR supersedes_id IN (SELECT id FROM pd_memory)))",
                [&repo], |row| row.get(0))?;
            if cross { return Err(Error::ProjectReferenced); }
            db.execute_batch("UPDATE memory_items SET source_run_id=CASE WHEN source_run_id IN (SELECT id FROM pd_runs) THEN NULL ELSE source_run_id END, source_turn_id=CASE WHEN source_turn_id IN (SELECT id FROM pd_turns) THEN NULL ELSE source_turn_id END, supersedes_id=CASE WHEN supersedes_id IN (SELECT id FROM pd_memory) THEN NULL ELSE supersedes_id END WHERE scope='global' AND (source_run_id IN (SELECT id FROM pd_runs) OR source_turn_id IN (SELECT id FROM pd_turns) OR supersedes_id IN (SELECT id FROM pd_memory));")?;
            // Reminder: every new store table must be classified in project_delete.rs
            // and crates/polyclave-store/tests/project_delete.rs.
            // `maintenance_jobs` is host-wide and names no project, so it stays.
            // Given-up wakeups name the same entities as the journal does.
            for table in ["change_log", "notification_failures"] {
                db.execute(&format!("DELETE FROM {table} WHERE (topic='message' AND entity_id IN (SELECT CAST(id AS TEXT) FROM pd_messages)) OR (topic='turn' AND entity_id IN (SELECT CAST(id AS TEXT) FROM pd_turns)) OR (topic='attempt' AND entity_id IN (SELECT CAST(id AS TEXT) FROM pd_attempts)) OR (topic='ticket' AND entity_id IN (SELECT id FROM pd_tickets)) OR (topic IN ('run','hub_receipt','inbox') AND entity_id IN (SELECT id FROM pd_runs)) OR (topic='inbox' AND entity_id IN (SELECT id FROM pd_sessions)) OR (topic='memory' AND entity_id IN (SELECT id FROM pd_memory)) OR (topic='council' AND entity_id IN (SELECT id FROM pd_councils)) OR (topic='pr_gate' AND entity_id IN (SELECT id FROM pd_gates))"), [])?;
            }
            for sql in [
                "DELETE FROM hub_thread_ack WHERE session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM hub_input_requests WHERE session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM hub_input_recovery WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM hub_turn_profiles WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM stop_unknown_processes WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM hub_api_replay WHERE message_id IN (SELECT id FROM pd_messages)",
                "DELETE FROM hub_api_turn_events WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM hub_provider_threads WHERE session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM remote_dispatches WHERE hub_session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM events WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM results WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM hub_consumed_receipts WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM stage_outcome_corrections WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM stage_runs WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM mesh_admissions WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM run_publish_origins WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM test_results WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM run_usage_telemetry WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM pr_reviews WHERE pr_gate_id IN (SELECT id FROM pd_gates)",
                "DELETE FROM pr_gate_checks WHERE pr_gate_id IN (SELECT id FROM pd_gates)",
                "DELETE FROM pr_gate_fix_commits WHERE pr_gate_id IN (SELECT id FROM pd_gates)",
                "DELETE FROM ticket_replay_commits WHERE ticket_id IN (SELECT id FROM pd_tickets)",
                "DELETE FROM council_proposals WHERE council_id IN (SELECT id FROM pd_councils)",
                "DELETE FROM council_checkpoints WHERE council_id IN (SELECT id FROM pd_councils)",
                "DELETE FROM councils WHERE id IN (SELECT id FROM pd_councils)",
                "DELETE FROM pr_gates WHERE id IN (SELECT id FROM pd_gates)",
                "DELETE FROM memory_items WHERE id IN (SELECT id FROM pd_memory)",
                "DELETE FROM messages WHERE id IN (SELECT id FROM pd_messages)",
                "DELETE FROM turns WHERE id IN (SELECT id FROM pd_turns)",
                "DELETE FROM attempts WHERE id IN (SELECT id FROM pd_attempts)",
                "DELETE FROM runs WHERE id IN (SELECT id FROM pd_runs)",
                "DELETE FROM tickets WHERE id IN (SELECT id FROM pd_tickets)",
                "DELETE FROM sessions WHERE id IN (SELECT id FROM pd_sessions)",
            ] { db.execute(sql, [])?; }
            for table in ["admission_policies", "project_settings", "project_control_state", "project_branch_cleanups", "merge_branch_cleanups", "hidden_projects", "stop_unknown_processes", "stage_authorizations"] {
                db.execute(&format!("DELETE FROM {table} WHERE repo_cwd=?1"), [&repo])?;
            }
            // The position is stored under the canonical path, which need not be
            // the spelling this deletion names.
            for spelling in crate::control_mode::repo_cwd_variants(&repo)? {
                db.execute("DELETE FROM lead_positions WHERE repo_cwd=?1", [spelling])?;
            }
            db.execute("DELETE FROM change_log WHERE topic='project_deleted' AND entity_id=?1", [&repo])?;
            let foreign_violation: bool = db.query_row("SELECT EXISTS(SELECT * FROM pragma_foreign_key_check EXCEPT SELECT * FROM pd_old_fk)", [], |row| row.get(0))?;
            if foreign_violation { return Err(Error::ProjectReferenced); }
            db.execute_batch("DROP TABLE pd_old_fk; DROP TABLE pd_sessions; DROP TABLE pd_runs; DROP TABLE pd_tickets; DROP TABLE pd_attempts; DROP TABLE pd_turns; DROP TABLE pd_messages; DROP TABLE pd_gates; DROP TABLE pd_councils; DROP TABLE pd_memory;")?;
            Store::append_change(db, ChangeTopic::ProjectDeleted, &repo, &json!({"repo_cwd":repo}))?;
            db.execute(
                "INSERT INTO project_deletions(repo_cwd,inventory) VALUES(?1,?2)",
                rusqlite::params![repo,serde_json::to_string(&deleted)?],
            )?;
            Ok((db.last_insert_rowid(), deleted))
        })
    }
}
