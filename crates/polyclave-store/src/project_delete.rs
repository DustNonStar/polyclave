use crate::{Error, Result, Store};
use polyclave_proto::ChangeTopic;
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveWork {
    Run(String),
    HubTurn(i64),
    PrGate(String),
    Council(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedProject {
    pub run_ids: Vec<String>,
    pub session_ids: Vec<String>,
    pub worktree_paths: Vec<String>,
}

fn live_work(db: &Connection, repo: &str) -> Result<Option<LiveWork>> {
    for (sql, kind) in [
        ("SELECT id FROM runs WHERE repo_cwd=?1 AND status IN ('pending','running') LIMIT 1", 0),
        ("SELECT CAST(t.id AS TEXT) FROM turns t JOIN sessions s ON s.id=t.session_id WHERE s.repo_cwd=?1 AND s.role='hub' AND t.status='running' LIMIT 1", 1),
        ("SELECT g.id FROM pr_gates g JOIN runs r ON r.id=g.run_id WHERE r.repo_cwd=?1 AND g.status NOT IN ('merged','escalated','failed') LIMIT 1", 2),
        ("SELECT id FROM councils WHERE repo_cwd=?1 AND status IN ('running','awaiting_user') LIMIT 1", 3),
    ] {
        let id: Option<String> = db.query_row(sql, [repo], |row| row.get(0)).optional()?;
        if let Some(id) = id {
            return Ok(Some(match kind {
                0 => LiveWork::Run(id),
                1 => LiveWork::HubTurn(id.parse().map_err(|_| Error::Invalid("invalid turn id"))?),
                2 => LiveWork::PrGate(id),
                _ => LiveWork::Council(id),
            }));
        }
    }
    Ok(None)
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
        let repo = repo_cwd.to_owned();
        self.write(move |db| {
            let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM runs WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM tickets WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM councils WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM hidden_projects WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM project_settings WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM admission_policies WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM project_branch_cleanups WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM merge_branch_cleanups WHERE repo_cwd=?1 UNION ALL SELECT 1 FROM memory_items WHERE repo_cwd=?1 AND scope IN ('project','run'))", [&repo], |row| row.get(0))?;
            if !exists { return Err(Error::NotFound); }
            if let Some(work) = live_work(db, &repo)? { return Err(Error::ProjectLiveWork(work)); }
            let deleted = DeletedProject {
                run_ids: strings(db, "SELECT id FROM runs WHERE repo_cwd=?1 ORDER BY id", &repo)?,
                session_ids: strings(db, "SELECT id FROM sessions WHERE repo_cwd=?1 ORDER BY id", &repo)?,
                worktree_paths: strings(db, "SELECT a.worktree_path FROM attempts a JOIN runs r ON r.id=a.run_id WHERE r.repo_cwd=?1 ORDER BY a.id", &repo)?,
            };
            db.execute_batch("PRAGMA defer_foreign_keys=ON; CREATE TEMP TABLE pd_sessions AS SELECT id FROM sessions WHERE 0; CREATE TEMP TABLE pd_runs AS SELECT id FROM runs WHERE 0; CREATE TEMP TABLE pd_tickets AS SELECT id FROM tickets WHERE 0; CREATE TEMP TABLE pd_attempts AS SELECT id FROM attempts WHERE 0; CREATE TEMP TABLE pd_turns AS SELECT id FROM turns WHERE 0; CREATE TEMP TABLE pd_messages AS SELECT id FROM messages WHERE 0; CREATE TEMP TABLE pd_gates AS SELECT id FROM pr_gates WHERE 0; CREATE TEMP TABLE pd_councils AS SELECT id FROM councils WHERE 0; CREATE TEMP TABLE pd_memory AS SELECT id FROM memory_items WHERE 0;")?;
            for (table, sql) in [
                ("pd_sessions", "SELECT id FROM sessions WHERE repo_cwd=?1"),
                ("pd_runs", "SELECT id FROM runs WHERE repo_cwd=?1"),
                ("pd_tickets", "SELECT id FROM tickets WHERE repo_cwd=?1"),
                ("pd_attempts", "SELECT id FROM attempts WHERE run_id IN (SELECT id FROM pd_runs) AND ?1 IS NOT NULL"),
                ("pd_turns", "SELECT id FROM turns WHERE session_id IN (SELECT id FROM pd_sessions) AND ?1 IS NOT NULL"),
                ("pd_messages", "SELECT id FROM messages WHERE session_id IN (SELECT id FROM pd_sessions) AND ?1 IS NOT NULL"),
                ("pd_gates", "SELECT id FROM pr_gates WHERE run_id IN (SELECT id FROM pd_runs) AND ?1 IS NOT NULL"),
                ("pd_councils", "SELECT id FROM councils WHERE repo_cwd=?1"),
                ("pd_memory", "SELECT id FROM memory_items WHERE scope IN ('project','run') AND repo_cwd=?1"),
            ] {
                db.execute(&format!("INSERT INTO {table} {sql}"), [&repo])?;
            }
            let cross: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM memory_items WHERE repo_cwd IS NOT NULL AND repo_cwd != ?1 AND (source_run_id IN (SELECT id FROM pd_runs) OR source_turn_id IN (SELECT id FROM pd_turns) OR supersedes_id IN (SELECT id FROM pd_memory)))",
                [&repo], |row| row.get(0))?;
            if cross { return Err(Error::ProjectReferenced); }
            db.execute_batch("UPDATE memory_items SET source_run_id=CASE WHEN source_run_id IN (SELECT id FROM pd_runs) THEN NULL ELSE source_run_id END, source_turn_id=CASE WHEN source_turn_id IN (SELECT id FROM pd_turns) THEN NULL ELSE source_turn_id END, supersedes_id=CASE WHEN supersedes_id IN (SELECT id FROM pd_memory) THEN NULL ELSE supersedes_id END WHERE scope='global';")?;
            for sql in [
                "DELETE FROM change_log WHERE (topic='message' AND entity_id IN (SELECT CAST(id AS TEXT) FROM pd_messages)) OR (topic='turn' AND entity_id IN (SELECT CAST(id AS TEXT) FROM pd_turns)) OR (topic='attempt' AND entity_id IN (SELECT CAST(id AS TEXT) FROM pd_attempts)) OR (topic='ticket' AND entity_id IN (SELECT id FROM pd_tickets)) OR (topic IN ('run','hub_receipt','inbox') AND entity_id IN (SELECT id FROM pd_runs)) OR (topic='inbox' AND entity_id IN (SELECT id FROM pd_sessions)) OR (topic='memory' AND entity_id IN (SELECT id FROM pd_memory)) OR (topic='council' AND entity_id IN (SELECT id FROM pd_councils)) OR (topic='pr_gate' AND entity_id IN (SELECT id FROM pd_gates))",
                "DELETE FROM hub_thread_ack WHERE session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM hub_input_requests WHERE session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM hub_input_recovery WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM hub_turn_profiles WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM hub_api_replay WHERE message_id IN (SELECT id FROM pd_messages)",
                "DELETE FROM hub_provider_threads WHERE session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM remote_dispatches WHERE hub_session_id IN (SELECT id FROM pd_sessions)",
                "DELETE FROM events WHERE turn_id IN (SELECT id FROM pd_turns)",
                "DELETE FROM results WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM hub_consumed_receipts WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM mesh_admissions WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM run_publish_origins WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM test_results WHERE run_id IN (SELECT id FROM pd_runs)",
                "DELETE FROM pr_reviews WHERE pr_gate_id IN (SELECT id FROM pd_gates)",
                "DELETE FROM pr_gate_checks WHERE pr_gate_id IN (SELECT id FROM pd_gates)",
                "DELETE FROM pr_gate_fix_commits WHERE pr_gate_id IN (SELECT id FROM pd_gates)",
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
            for table in ["admission_policies", "project_settings", "project_branch_cleanups", "merge_branch_cleanups", "hidden_projects"] {
                db.execute(&format!("DELETE FROM {table} WHERE repo_cwd=?1"), [&repo])?;
            }
            db.execute("DELETE FROM change_log WHERE topic='project_deleted' AND entity_id=?1", [&repo])?;
            let foreign_violation: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)", [], |row| row.get(0))?;
            if foreign_violation { return Err(Error::ProjectReferenced); }
            db.execute_batch("DROP TABLE pd_sessions; DROP TABLE pd_runs; DROP TABLE pd_tickets; DROP TABLE pd_attempts; DROP TABLE pd_turns; DROP TABLE pd_messages; DROP TABLE pd_gates; DROP TABLE pd_councils; DROP TABLE pd_memory;")?;
            Store::append_change(db, ChangeTopic::ProjectDeleted, &repo, &json!({"repo_cwd":repo}))?;
            Ok(deleted)
        })
    }
}
