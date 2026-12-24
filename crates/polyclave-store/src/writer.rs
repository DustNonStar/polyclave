use crate::{enum_value, now, Error, Result};
use polyclave_proto::{ChangeTopic, SseEnvelope};
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce(&mut Connection) + Send + 'static>;
const KEEP_CHANGES: i64 = 10_000;
const MAX_IDLE_READERS: usize = 4;

#[derive(Clone)]
pub struct Store(Arc<Inner>);

#[cfg(test)]
type ReadGate = Box<dyn FnOnce() + Send>;

// Only a scoped predicate is shared with the local MCP handler. It is
// never serialized, attached to a database job, or shared across stores.
type TurnFilter = Arc<dyn Fn(&Value) -> bool + Send + Sync>;

struct TurnGuard(Arc<Inner>, i64);
impl Drop for TurnGuard {
    fn drop(&mut self) {
        self.0
            .turn_filters
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}

struct Inner {
    path: PathBuf,
    sender: Option<mpsc::SyncSender<Job>>,
    thread: Option<JoinHandle<()>>,
    writer_stopped: AtomicBool,
    readers: Mutex<Vec<Connection>>,
    #[cfg(test)]
    read_gate_armed: AtomicBool,
    #[cfg(test)]
    read_gate: Mutex<Option<ReadGate>>,
    mcp_activity: Mutex<HashMap<i64, Instant>>,
    turn_activity: Mutex<HashMap<i64, Instant>>,
    device_streams: crate::stage3::DeviceStreams,
    turn_filters: Mutex<HashMap<i64, TurnFilter>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.thread.take() {
            // Normally owned by the host. Never join the current thread if a
            // job held the final Store handle.
            if worker.thread().id() != std::thread::current().id() {
                let _ = worker.join();
            }
        }
    }
}

fn configure(c: &Connection) -> Result<()> {
    c.busy_timeout(Duration::from_millis(5000))?;
    c.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

#[derive(Debug)]
pub enum Changes {
    Events(Vec<SseEnvelope>),
    ResyncRequired,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut db = Connection::open(&path)?;
        configure(&db)?;
        let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        if mode != "wal" {
            return Err(Error::Invalid("SQLite WAL mode is required"));
        }
        db.pragma_update(None, "synchronous", "FULL")?;
        let migration = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = migration.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version == 0 {
            migration.execute_batch(include_str!("schema.sql"))?;
            migration.pragma_update(None, "user_version", 1)?;
        }
        if version <= 1 {
            migration.execute_batch("ALTER TABLE turns ADD COLUMN mcp_revoked INTEGER NOT NULL DEFAULT 0 CHECK (mcp_revoked IN (0, 1));")?;
            migration.pragma_update(None, "user_version", 2)?;
        }
        if version <= 2 {
            migration.execute_batch("
                CREATE TABLE hub_input_requests(
                    session_id TEXT NOT NULL REFERENCES sessions(id),request_id TEXT NOT NULL,
                    message_id INTEGER NOT NULL UNIQUE REFERENCES messages(id),PRIMARY KEY(session_id,request_id));
                CREATE TABLE hub_input_recovery(turn_id INTEGER PRIMARY KEY REFERENCES turns(id));
                CREATE TABLE hub_turn_profiles(turn_id INTEGER PRIMARY KEY REFERENCES turns(id),profile_id TEXT NOT NULL REFERENCES provider_profiles(id));
                CREATE TABLE hub_thread_ack(
                    session_id TEXT NOT NULL,profile_id TEXT NOT NULL,message_id INTEGER NOT NULL REFERENCES messages(id),
                    FOREIGN KEY(session_id,profile_id) REFERENCES hub_provider_threads(session_id,profile_id),
                    PRIMARY KEY(session_id,profile_id,message_id));")?;
            migration.pragma_update(None, "user_version", 3)?;
        }
        if version <= 3 {
            migration.execute_batch("
                CREATE TABLE hub_consumed_receipts(run_id TEXT NOT NULL REFERENCES runs(id),status TEXT NOT NULL,
                    PRIMARY KEY(run_id,status));
                ALTER TABLE admission_policies ADD COLUMN human_actors_json TEXT NOT NULL DEFAULT '[]';")?;
            migration.pragma_update(None, "user_version", 4)?;
        }
        if version <= 4 {
            migration.execute_batch(
                "CREATE TABLE hub_api_replay(
                message_id INTEGER PRIMARY KEY REFERENCES messages(id),
                transcript_json TEXT NOT NULL);",
            )?;
            migration.pragma_update(None, "user_version", 5)?;
        }
        if version <= 5 {
            // Stage 2: additive and idempotent.
            migration.execute_batch(crate::stage2::SCHEMA)?;
            migration.pragma_update(None, "user_version", 6)?;
        }
        if version <= 6 {
            // Stage 3: additive and idempotent.
            migration.execute_batch(crate::stage3::SCHEMA)?;
            migration.pragma_update(None, "user_version", 7)?;
        }
        if version <= 7 {
            // Stage 4: additive and idempotent.
            migration.execute_batch(crate::stage4::SCHEMA)?;
            migration.pragma_update(None, "user_version", 8)?;
        }
        if version <= 8 {
            migration.execute_batch(
                "CREATE TRIGGER IF NOT EXISTS memory_items_invalidate_emb
                 AFTER UPDATE OF title, content, tags_json ON memory_items
                 BEGIN
                   UPDATE memory_items SET embedding_blob = NULL WHERE rowid = new.rowid;
                 END;",
            )?;
            migration.pragma_update(None, "user_version", 9)?;
        }
        if version <= 9 {
            // Origin snapshot for the PR gate publish step: additive.
            migration.execute_batch(crate::publish::SCHEMA)?;
            migration.pragma_update(None, "user_version", 10)?;
        } else if version > 11 {
            return Err(Error::Invalid("unsupported database schema"));
        }
        // Additive upgrades that check the live schema instead of user_version,
        // so they apply once to every v10 ledger, new or existing.
        migration.execute_batch("DROP TABLE IF EXISTS cua_lock_state;")?;
        crate::attempts::upgrade(&migration)?;
        crate::hub::upgrade(&migration)?;
        crate::stage2::upgrade(&migration)?;
        crate::stage4::upgrade(&migration)?;
        crate::mesh_limits::upgrade(&migration)?;
        crate::remote_dispatch::upgrade(&migration)?;
        crate::role_presets::upgrade(&migration)?;
        crate::repo_scm::upgrade(&migration)?;
        crate::hidden_projects::upgrade(&migration)?;
        crate::control_mode::upgrade(&migration)?;
        crate::lead_wait::upgrade(&migration)?;
        crate::scm_cursors::upgrade(&migration)?;
        crate::test_results::upgrade(&migration)?;
        crate::run_telemetry::upgrade(&migration)?;
        crate::maintenance::upgrade(&migration)?;
        crate::stage3::upgrade_device_access(&migration)?;
        crate::stage3::upgrade_notification_progress(&migration)?;
        migration.execute_batch("CREATE TABLE IF NOT EXISTS host_codex_settings (singleton INTEGER PRIMARY KEY CHECK(singleton=1), service_tier TEXT); INSERT OR IGNORE INTO host_codex_settings(singleton, service_tier) VALUES(1, NULL);")?;
        migration.execute_batch("CREATE TABLE IF NOT EXISTS host_stall_settings (singleton INTEGER PRIMARY KEY CHECK(singleton=1), limit_minutes INTEGER NOT NULL DEFAULT 10 CHECK(limit_minutes BETWEEN 0 AND 1440)); INSERT OR IGNORE INTO host_stall_settings(singleton, limit_minutes) VALUES(1, 10);")?;
        if version <= 10 {
            merge_project_hubs(&migration)?;
            migration.pragma_update(None, "user_version", 11)?;
        }
        migration.commit()?;
        upgrade_provider_profiles(&mut db)?;
        upgrade_runs_vendor(&mut db)?;
        upgrade_council_proposals_vendor(&mut db)?;
        upgrade_pr_reviews_vendor(&mut db)?;
        upgrade_ticket_budget(&mut db)?;
        // Rebuilds above can replace tables and their project write fences.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::project_delete::upgrade(&tx)?;
        tx.commit()?;
        let (tx, rx) = mpsc::sync_channel::<Job>(128);
        let thread = std::thread::Builder::new()
            .name("polyclave-sqlite-writer".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&mut db);
                }
            })
            .map_err(|_| Error::WriterUnavailable)?;
        Ok(Self(Arc::new(Inner {
            path,
            sender: Some(tx),
            thread: Some(thread),
            writer_stopped: AtomicBool::new(false),
            readers: Mutex::new(Vec::new()),
            #[cfg(test)]
            read_gate_armed: AtomicBool::new(false),
            #[cfg(test)]
            read_gate: Mutex::new(None),
            mcp_activity: Mutex::new(HashMap::new()),
            turn_activity: Mutex::new(HashMap::new()),
            device_streams: crate::stage3::DeviceStreams::default(),
            turn_filters: Mutex::new(HashMap::new()),
        })))
    }

    pub(crate) fn device_streams(&self) -> crate::stage3::DeviceStreams {
        self.0.device_streams.clone()
    }

    pub fn guard_turn_output(
        &self,
        turn: i64,
        allow: impl Fn(&Value) -> bool + Send + Sync + 'static,
    ) -> Result<impl Drop> {
        let mut filters = self.0.turn_filters.lock().map_err(|_| Error::Closed)?;
        if filters.contains_key(&turn) {
            return Err(Error::ConflictError);
        }
        filters.insert(turn, Arc::new(allow));
        Ok(TurnGuard(self.0.clone(), turn))
    }

    pub fn turn_output_allowed(&self, turn: i64, value: &Value) -> Result<bool> {
        let filter = self
            .0
            .turn_filters
            .lock()
            .map_err(|_| Error::Closed)?
            .get(&turn)
            .cloned();
        if let Some(allow) = filter {
            return Ok(allow(value));
        }
        // A late RPC from a released process must fail closed between
        // process teardown and the terminal ledger transaction. In-process
        // turns (e.g. consult) never received a CLI environment.
        self.read(|db| {
            Ok(db.query_row(
                "SELECT os_proc_id IS NULL FROM turns WHERE id=?1",
                [turn],
                |r| r.get(0),
            )?)
        })
    }

    /// Returns the filesystem path to the SQLite database file.
    pub fn db_path(&self) -> &Path {
        &self.0.path
    }

    #[cfg(test)]
    pub fn gate_next_read(&self, gate: impl FnOnce() + Send + 'static) {
        let mut slot = self.0.read_gate.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(Box::new(gate));
        self.0.read_gate_armed.store(true, Ordering::Release);
    }

    /// Record the monotonic timestamp of the latest authenticated MCP request for `turn_id`.
    pub fn record_hub_mcp_activity(&self, turn_id: i64) {
        let now = Instant::now();
        {
            let mut map = self
                .0
                .mcp_activity
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.insert(turn_id, now);
        }
        let mut turn_map = self
            .0
            .turn_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        turn_map.insert(turn_id, now);
    }

    /// Return the monotonic timestamp of the latest authenticated MCP request for `turn_id`, if any.
    pub fn last_hub_mcp_activity(&self, turn_id: i64) -> Option<Instant> {
        let map = self
            .0
            .mcp_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.get(&turn_id).copied()
    }

    /// Record the monotonic timestamp of any observed activity (output line, MCP call) for `turn_id`.
    pub fn record_hub_turn_activity(&self, turn_id: i64) {
        let mut map = self
            .0
            .turn_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(turn_id, Instant::now());
    }

    /// Return the monotonic timestamp of the latest observed activity for `turn_id`, if any.
    pub fn last_hub_turn_activity(&self, turn_id: i64) -> Option<Instant> {
        let map = self
            .0
            .turn_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.get(&turn_id).copied()
    }

    /// Remove any recorded MCP and turn activity timestamps for `turn_id`.
    pub fn clear_hub_mcp_activity(&self, turn_id: i64) {
        {
            let mut map = self
                .0
                .mcp_activity
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.remove(&turn_id);
        }
        let mut turn_map = self
            .0
            .turn_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        turn_map.remove(&turn_id);
    }

    /// A preflight for operations with side effects before their first write,
    /// not a guarantee of commit. Only reopening the Store restores service.
    pub fn ensure_writable(&self) -> Result<()> {
        if self.0.writer_stopped.load(Ordering::Acquire)
            || self.0.thread.as_ref().is_none_or(JoinHandle::is_finished)
        {
            return Err(Error::WriterUnavailable);
        }
        Ok(())
    }

    fn writer_disconnected(&self) -> Error {
        // A lost reply may precede thread termination and may follow commit.
        // Latch the failure across clones immediately; never replay the job.
        self.0.writer_stopped.store(true, Ordering::Release);
        Error::WriterUnavailable
    }

    pub fn write<T, F>(&self, job: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T> + Send + 'static,
    {
        self.ensure_writable()?;
        if self
            .0
            .thread
            .as_ref()
            .is_some_and(|t| t.thread().id() == std::thread::current().id())
        {
            return Err(Error::Invalid("recursive writer job"));
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.0
            .sender
            .as_ref()
            .ok_or(Error::WriterUnavailable)?
            .send(Box::new(move |db| {
                let result = (|| {
                    let tr = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                    let result = job(&tr)?;
                    tr.commit()?;
                    Ok(result)
                })();
                let _ = tx.send(result);
            }))
            .map_err(|_| self.writer_disconnected())?;
        // A normal transaction error is a delivered reply, not a disconnect.
        rx.recv().map_err(|_| self.writer_disconnected())?
    }

    pub fn read<T>(&self, job: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        #[cfg(test)]
        if self.0.read_gate_armed.load(Ordering::Acquire)
            && self.0.read_gate_armed.swap(false, Ordering::AcqRel)
        {
            if let Some(gate) = self.0.read_gate.lock().map_err(|_| Error::Closed)?.take() {
                gate();
            }
        }
        let db = self.0.readers.lock().map_err(|_| Error::Closed)?.pop();
        let db = if let Some(db) = db {
            db
        } else {
            let db = Connection::open_with_flags(&self.0.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            configure(&db)?;
            db
        };
        let output = job(&db);
        let mut pool = self.0.readers.lock().map_err(|_| Error::Closed)?;
        if pool.len() < MAX_IDLE_READERS {
            pool.push(db);
        }
        output
    }

    pub fn changes(&self, since: Option<i64>) -> Result<Changes> {
        self.read(|db| {
            let (min, max): (Option<i64>, Option<i64>) =
                db.query_row("SELECT MIN(seq), MAX(seq) FROM change_log", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            let (Some(min), Some(max)) = (min, max) else {
                return Ok(if since.is_some_and(|s| s != 0) {
                    Changes::ResyncRequired
                } else {
                    Changes::Events(Vec::new())
                });
            };
            if since.is_some_and(|s| s < min - 1 || s > max) {
                return Ok(Changes::ResyncRequired);
            }
            let mut stmt = db.prepare(
                "SELECT seq,topic,entity_id,payload_json,created_at
                 FROM change_log WHERE seq > ?1 ORDER BY seq",
            )?;
            let mut rows = stmt.query([since.unwrap_or(0)])?;
            let mut all = Vec::new();
            while let Some(r) = rows.next()? {
                all.push(SseEnvelope {
                    seq: r.get(0)?,
                    topic: crate::decode_enum(&r.get::<_, String>(1)?)?,
                    entity_id: r.get(2)?,
                    payload: crate::parse_json(r.get(3)?, 3)?,
                    created_at: r.get(4)?,
                });
            }
            Ok(Changes::Events(all))
        })
    }

    pub fn append_change(
        db: &Connection,
        topic: ChangeTopic,
        entity_id: &str,
        payload: &Value,
    ) -> Result<i64> {
        fn sensitive(v: &Value) -> bool {
            match v {
                Value::Object(o) => {
                    [
                        "mcp_token",
                        "local_auth_token",
                        "bot_token",
                        "reviewer_token",
                    ]
                    .iter()
                    .any(|k| o.contains_key(*k))
                        || o.values().any(sensitive)
                }
                Value::Array(xs) => xs.iter().any(sensitive),
                _ => false,
            }
        }
        if sensitive(payload) {
            return Err(Error::Invalid("secret field in public event"));
        }
        db.execute(
            "INSERT INTO change_log(topic,entity_id,payload_json,created_at) VALUES(?1,?2,?3,?4)",
            params![
                enum_value(topic)?,
                entity_id,
                serde_json::to_string(payload)?,
                now(db)?
            ],
        )?;
        let seq = db.last_insert_rowid();
        db.execute(
            "DELETE FROM change_log WHERE seq <= COALESCE((SELECT seq FROM change_log
                   ORDER BY seq DESC LIMIT 1 OFFSET ?1), 0)",
            [KEEP_CHANGES],
        )?;
        Ok(seq)
    }
}

fn merge_project_hubs(db: &Transaction<'_>) -> Result<()> {
    let pairs = {
        let mut q = db.prepare("SELECT s.id, (SELECT k.id FROM sessions k WHERE k.role='hub' AND k.repo_cwd=s.repo_cwd ORDER BY k.created_at,k.id LIMIT 1) FROM sessions s WHERE s.role='hub' ORDER BY s.created_at,s.id")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (old, keep) in pairs {
        if old == keep {
            continue;
        }
        db.execute("DELETE FROM hub_thread_ack WHERE session_id=?1", [&old])?;
        db.execute(
            "DELETE FROM hub_provider_threads WHERE session_id=?1",
            [&old],
        )?;
        for (table, column) in [
            ("runs", "hub_session_id"),
            ("hub_input_requests", "session_id"),
            ("remote_dispatches", "hub_session_id"),
        ] {
            let requests = {
                let mut q = db.prepare(&format!(
                    "SELECT request_id FROM {table} WHERE {column}=?1 ORDER BY request_id"
                ))?;
                let rows = q.query_map([&old], |r| r.get::<_, String>(0))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            for request in requests {
                let exists: bool = db.query_row(
                    &format!(
                        "SELECT EXISTS(SELECT 1 FROM {table} WHERE {column}=?1 AND request_id=?2)"
                    ),
                    params![keep, request],
                    |r| r.get(0),
                )?;
                if exists {
                    let base = format!("{old}:{request}");
                    let mut candidate = base.clone();
                    let mut suffix = 0;
                    while db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {column} IN (?1,?2) AND request_id=?3)"), params![keep, old, candidate], |r| r.get::<_, bool>(0))? {
                        suffix += 1;
                        candidate = format!("{base}:{suffix}");
                    }
                    db.execute(
                        &format!(
                            "UPDATE {table} SET request_id=?3 WHERE {column}=?1 AND request_id=?2"
                        ),
                        params![old, request, candidate],
                    )?;
                }
            }
        }
        db.execute("UPDATE turns SET status='interrupted', end_reason='host_lost', ended_at=COALESCE(ended_at,?3) WHERE session_id=?1 AND status='running' AND run_id IS NULL AND mode!='consult' AND EXISTS(SELECT 1 FROM turns WHERE session_id=?2 AND status='running' AND run_id IS NULL AND mode!='consult')", params![old, keep, now(db)?])?;
        for (table, column) in [
            ("messages", "session_id"),
            ("turns", "session_id"),
            ("tickets", "hub_session_id"),
            ("runs", "hub_session_id"),
            ("hub_input_requests", "session_id"),
            ("remote_dispatches", "hub_session_id"),
        ] {
            db.execute(
                &format!("UPDATE {table} SET {column}=?2 WHERE {column}=?1"),
                params![old, keep],
            )?;
        }
        db.execute("DELETE FROM sessions WHERE id=?1", [&old])?;
    }
    db.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS idx_sessions_one_hub_per_repo ON sessions(repo_cwd) WHERE role='hub';")?;
    Ok(())
}

fn upgrade_ticket_budget(db: &mut Connection) -> Result<()> {
    let sql: String = db.query_row(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='tickets'",
        [],
        |r| r.get(0),
    )?;
    if sql.contains("BETWEEN 1 AND 100") {
        return Ok(());
    }
    let foreign_keys: bool = db.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
    db.pragma_update(None, "foreign_keys", false)?;
    let res = (|| -> Result<()> {
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE tickets_rebuilt (
          id TEXT PRIMARY KEY, hub_session_id TEXT NOT NULL REFERENCES sessions(id),
          repo_cwd TEXT NOT NULL, title TEXT NOT NULL, mandate_json TEXT NOT NULL,
          source_kind TEXT NOT NULL CHECK (source_kind IN ('explicit_user', 'inferred_event')),
          basis_msg_id INTEGER UNIQUE REFERENCES messages(id),
          max_runs INTEGER NOT NULL DEFAULT 4 CHECK (max_runs BETWEEN 1 AND 100),
          runs_used INTEGER NOT NULL DEFAULT 0 CHECK (runs_used >= 0),
          status TEXT NOT NULL CHECK (status IN ('proposed', 'active', 'blocked_on_user', 'done', 'cancelled')),
          blocked_reason TEXT CHECK (blocked_reason IS NULL OR blocked_reason IN ('budget', 'pause')),
          created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
          INSERT INTO tickets_rebuilt(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,basis_msg_id,max_runs,runs_used,status,blocked_reason,created_at,updated_at)
            SELECT id,hub_session_id,repo_cwd,title,mandate_json,source_kind,basis_msg_id,max_runs,runs_used,status,blocked_reason,created_at,updated_at FROM tickets;
          DROP TABLE tickets;
          ALTER TABLE tickets_rebuilt RENAME TO tickets;")?;
        tx.commit()?;
        Ok(())
    })();
    db.pragma_update(None, "foreign_keys", foreign_keys)?;
    res
}

fn upgrade_provider_profiles(db: &mut Connection) -> Result<()> {
    let sql: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='provider_profiles'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(sql) = sql else {
        return Ok(());
    };
    if sql.contains("'agy_cli'") && sql.contains("'dsh_cli'") && sql.contains("'mcode_cli'") {
        return Ok(());
    }
    db.pragma_update(None, "foreign_keys", false)?;
    let res = (|| -> Result<()> {
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE provider_profiles_rebuilt (
                id              TEXT PRIMARY KEY,
                display_name    TEXT NOT NULL,
                kind            TEXT NOT NULL CHECK (kind IN ('openai_compat', 'anthropic_compat', 'codex_cli', 'claude_cli', 'agy_cli', 'dsh_cli', 'mcode_cli')),
                base_url        TEXT,
                keyring_account TEXT,
                models_json     TEXT NOT NULL,
                created_at      TEXT NOT NULL
             );
             INSERT INTO provider_profiles_rebuilt
               SELECT id, display_name, kind, base_url, keyring_account, models_json, created_at
               FROM provider_profiles;
             DROP TABLE provider_profiles;
             ALTER TABLE provider_profiles_rebuilt RENAME TO provider_profiles;",
        )?;
        tx.commit()?;
        Ok(())
    })();
    let _ = db.pragma_update(None, "foreign_keys", true);
    res
}

fn upgrade_runs_vendor(db: &mut Connection) -> Result<()> {
    let sql: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='runs'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(sql) = sql else {
        return Ok(());
    };
    if sql.contains("'agy'") && sql.contains("'dsh'") && sql.contains("'mcode'") {
        return Ok(());
    }
    db.pragma_update(None, "foreign_keys", false)?;
    let res = (|| -> Result<()> {
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE runs_rebuilt (
                id                  TEXT PRIMARY KEY,
                ticket_id           TEXT NOT NULL REFERENCES tickets(id),
                hub_session_id      TEXT NOT NULL REFERENCES sessions(id),
                worker_session_id   TEXT NOT NULL UNIQUE REFERENCES sessions(id),
                request_id          TEXT NOT NULL,
                repo_cwd            TEXT NOT NULL,
                vendor              TEXT NOT NULL CHECK (vendor IN ('codex', 'claude', 'agy', 'dsh', 'mcode')),
                model               TEXT,
                instructions        TEXT NOT NULL,
                context_refs_json   TEXT,
                mirror_remote       TEXT NOT NULL,
                base_branch         TEXT NOT NULL,
                base_sha            TEXT NOT NULL,
                review_only         INTEGER NOT NULL DEFAULT 0 CHECK (review_only IN (0, 1)),
                status              TEXT NOT NULL CHECK (status IN ('pending', 'running', 'done', 'interrupted', 'failed', 'needs_review')),
                current_attempt     INTEGER NOT NULL DEFAULT 0,
                max_attempts        INTEGER NOT NULL DEFAULT 5,
                accepted_attempt_id INTEGER,
                detail              TEXT,
                result_sha          TEXT,
                observed_sha        TEXT,
                result_source       TEXT CHECK (result_source IN ('agent', 'user')),
                resolution          TEXT,
                created_at          TEXT NOT NULL,
                updated_at          TEXT NOT NULL,
                reasoning_effort    TEXT
             );
             INSERT INTO runs_rebuilt(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,context_refs_json,mirror_remote,base_branch,base_sha,review_only,status,current_attempt,max_attempts,accepted_attempt_id,detail,result_sha,observed_sha,result_source,resolution,created_at,updated_at,reasoning_effort)
               SELECT id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,context_refs_json,mirror_remote,base_branch,base_sha,review_only,status,current_attempt,max_attempts,accepted_attempt_id,detail,result_sha,observed_sha,result_source,resolution,created_at,updated_at,reasoning_effort
               FROM runs;
             DROP TABLE runs;
             ALTER TABLE runs_rebuilt RENAME TO runs;
             CREATE UNIQUE INDEX IF NOT EXISTS idx_runs_idempotent_req ON runs(hub_session_id, request_id);",
        )?;
        tx.commit()?;
        Ok(())
    })();
    let _ = db.pragma_update(None, "foreign_keys", true);
    res
}

fn upgrade_council_proposals_vendor(db: &mut Connection) -> Result<()> {
    let sql: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='council_proposals'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(sql) = sql else {
        return Ok(());
    };
    if sql.contains("'mcode'") {
        return Ok(());
    }
    db.pragma_update(None, "foreign_keys", false)?;
    let res = (|| -> Result<()> {
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE council_proposals_rebuilt (
                id            TEXT PRIMARY KEY,
                council_id    TEXT NOT NULL REFERENCES councils(id),
                label         TEXT NOT NULL,
                vendor        TEXT NOT NULL CHECK (vendor IN ('codex', 'claude', 'agy', 'dsh', 'mcode')),
                model         TEXT NOT NULL,
                payload_json  TEXT NOT NULL,
                input_hash    TEXT NOT NULL,
                created_at    TEXT NOT NULL,
                UNIQUE (council_id, label)
             );
             INSERT INTO council_proposals_rebuilt(id,council_id,label,vendor,model,payload_json,input_hash,created_at)
               SELECT id,council_id,label,vendor,model,payload_json,input_hash,created_at
               FROM council_proposals;
             DROP TABLE council_proposals;
             ALTER TABLE council_proposals_rebuilt RENAME TO council_proposals;",
        )?;
        tx.commit()?;
        Ok(())
    })();
    let _ = db.pragma_update(None, "foreign_keys", true);
    res
}

fn upgrade_pr_reviews_vendor(db: &mut Connection) -> Result<()> {
    let sql: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='pr_reviews'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(sql) = sql else {
        return Ok(());
    };
    if sql.contains("'mcode'") {
        return Ok(());
    }
    db.pragma_update(None, "foreign_keys", false)?;
    let res = (|| -> Result<()> {
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE pr_reviews_rebuilt (
                id                TEXT PRIMARY KEY,
                pr_gate_id        TEXT NOT NULL REFERENCES pr_gates(id),
                reviewer_vendor   TEXT NOT NULL CHECK (reviewer_vendor IN ('codex', 'claude', 'agy', 'dsh', 'mcode')),
                reviewer_model    TEXT NOT NULL,
                reviewed_sha      TEXT NOT NULL,
                verdict           TEXT NOT NULL CHECK (verdict IN ('approve', 'revise')),
                comments          TEXT NOT NULL,
                github_review_id  INTEGER,
                created_at        TEXT NOT NULL,
                coverage_json     TEXT
             );
             INSERT INTO pr_reviews_rebuilt(id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,github_review_id,created_at,coverage_json)
               SELECT id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,github_review_id,created_at,coverage_json
               FROM pr_reviews;
             DROP TABLE pr_reviews;
             ALTER TABLE pr_reviews_rebuilt RENAME TO pr_reviews;",
        )?;
        tx.commit()?;
        Ok(())
    })();
    let _ = db.pragma_update(None, "foreign_keys", true);
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn gate_next_read_fires_once_and_disarms() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("writer-gate.sqlite")).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_hook = calls.clone();
        store.gate_next_read(move || {
            calls_hook.fetch_add(1, Ordering::SeqCst);
        });
        let first: i64 = store
            .read(|db| Ok(db.query_row("SELECT 1", [], |r| r.get(0))?))
            .unwrap();
        let second: i64 = store
            .read(|db| Ok(db.query_row("SELECT 2", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(first, 1);
        assert_eq!(second, 2);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
