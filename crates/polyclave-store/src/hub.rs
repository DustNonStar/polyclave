//! All Hub writes use the same writer transaction as Worker and memory writes.
use crate::{now, Error, Result, Store};
use polyclave_proto::ChangeTopic;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const TICKET_LEAD_MERGES_VERIFIED_BY_CHECK: &str =
    "CHECK(verified_by IN ('ancestor','patch_equivalent','squash_equivalent'))";

fn ticket_lead_merges_ddl(table_name: &str, if_not_exists: bool) -> String {
    let clause = if if_not_exists { "IF NOT EXISTS " } else { "" };
    format!(
        "CREATE TABLE {clause}{table_name}(
            ticket_id   TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
            run_id      TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
            result_sha  TEXT NOT NULL,
            merged_sha  TEXT NOT NULL,
            merger      TEXT NOT NULL,
            verified_at TEXT NOT NULL,
            verified_by TEXT NOT NULL DEFAULT 'ancestor' {TICKET_LEAD_MERGES_VERIFIED_BY_CHECK},
            PRIMARY KEY(ticket_id, run_id));"
    )
}

// A hold is not a delivery ACK. Keep the original message, provenance and
// request identity intact, but never replay a possibly executed instruction
// as a new request (including after a profile change or thread rebuild).
pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS hub_input_holds(
            message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
            delivery TEXT NOT NULL CHECK(delivery IN ('unknown','consumed')));
         CREATE TABLE IF NOT EXISTS hub_prompt_revisions(
            session_id TEXT NOT NULL,profile_id TEXT NOT NULL,
            handle TEXT NOT NULL, model TEXT NOT NULL, digests_json TEXT NOT NULL,
            PRIMARY KEY(session_id,profile_id),
            FOREIGN KEY(session_id,profile_id) REFERENCES hub_provider_threads(session_id,profile_id) ON DELETE CASCADE);
         CREATE TABLE IF NOT EXISTS stop_unknown_processes(
            id              INTEGER PRIMARY KEY AUTOINCREMENT,
            source          TEXT NOT NULL CHECK(source IN ('hub_turn','one_shot')),
            turn_id         INTEGER REFERENCES turns(id) ON DELETE SET NULL,
            session_id      TEXT,
            repo_cwd        TEXT,
            boot_epoch      TEXT NOT NULL,
            os_proc_id      TEXT,
            proc_started_at TEXT,
            reason          TEXT NOT NULL,
            created_at      TEXT NOT NULL,
            cleared_at      TEXT);
         -- Reminder: every new store table must be classified in project_delete.rs
         -- and crates/polyclave-store/tests/project_delete.rs.
         CREATE TABLE IF NOT EXISTS hub_api_turn_events(
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            turn_id      INTEGER NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
            kind         TEXT NOT NULL CHECK(kind IN ('request_send','tool_call')),
            tool_call_id TEXT,
            tool_name    TEXT,
            created_at   TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS idx_hub_api_turn_events_turn
            ON hub_api_turn_events(turn_id);",
    )?;
    db.execute_batch(&ticket_lead_merges_ddl("ticket_lead_merges", true))?;
    let has_verified_by: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('ticket_lead_merges') WHERE name='verified_by')",
        [],
        |r| r.get(0),
    )?;
    let lead_merges_sql: String = db.query_row(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='ticket_lead_merges'",
        [],
        |r| r.get(0),
    )?;
    if !has_verified_by || !lead_merges_sql.contains(TICKET_LEAD_MERGES_VERIFIED_BY_CHECK) {
        let verified_by_expr = if has_verified_by {
            "verified_by"
        } else {
            "'ancestor'"
        };
        let create_rebuilt = ticket_lead_merges_ddl("ticket_lead_merges_rebuilt", false);
        db.execute_batch(&format!(
            "{create_rebuilt}
             INSERT INTO ticket_lead_merges_rebuilt(ticket_id, run_id, result_sha, merged_sha, merger, verified_at, verified_by)
                 SELECT ticket_id, run_id, result_sha, merged_sha, merger, verified_at, {verified_by_expr}
                 FROM ticket_lead_merges;
             DROP TABLE ticket_lead_merges;
             ALTER TABLE ticket_lead_merges_rebuilt RENAME TO ticket_lead_merges;"
        ))?;
    }
    let has_blocked_reason: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('tickets') WHERE name='blocked_reason')",
        [],
        |r| r.get(0),
    )?;
    if !has_blocked_reason {
        db.execute_batch(
            "ALTER TABLE tickets ADD COLUMN blocked_reason TEXT CHECK (blocked_reason IS NULL OR blocked_reason IN ('budget', 'pause'));
             UPDATE tickets
                SET blocked_reason = CASE WHEN runs_used >= max_runs THEN 'budget' ELSE 'pause' END
              WHERE status = 'blocked_on_user';",
        )?;
    }
    let has_api_effect_tracked: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('turns') WHERE name='api_effect_tracked')",
        [],
        |r| r.get(0),
    )?;
    if !has_api_effect_tracked {
        db.execute_batch(
            "ALTER TABLE turns ADD COLUMN api_effect_tracked INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopUnknownProcess {
    pub id: i64,
    pub source: String,
    pub turn_id: Option<i64>,
    pub session_id: Option<String>,
    pub repo_cwd: Option<String>,
    pub boot_epoch: String,
    pub os_proc_id: Option<String>,
    pub proc_started_at: Option<String>,
    pub reason: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HubMessage {
    pub id: i64,
    pub turn_id: Option<i64>,
    pub source: String,
    pub text: String,
    pub reasoning: Option<String>,
    pub metadata: Option<Value>,
    pub queued: bool,
    pub created_at: String,
}

/// Read only by the host when building a request to the same registered provider.
pub struct ApiHistoryRow {
    pub message: HubMessage,
    pub same_profile: bool,
    pub replay: Option<Value>,
}

pub struct HubTurn {
    pub id: i64,
    pub session: String,
    pub profile: String,
    pub model: String,
    pub repo: String,
    pub summary: String,
    pub input: HubMessage,
    pub inputs: Vec<HubMessage>,
    mcp_token: String,
}
impl HubTurn {
    /// Only the host-side transport uses this, never serialization or logs.
    pub fn turn_credential(&self) -> &str {
        &self.mcp_token
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadDelta {
    pub handle: Option<String>,
    pub last_synced: i64,
    /// Digests of the system instructions, rendered memory brief and summary,
    /// in that order. None means this native thread/model needs a fresh prefix.
    pub prompt_digests: Option<[String; 3]>,
    pub messages: Vec<HubMessage>,
}
#[derive(Default)]
pub struct HubCompletion {
    pub text: String,
    pub reasoning: Option<String>,
    pub metadata: Option<Value>,
    pub native_thread: Option<String>,
    pub delivered: Vec<i64>,
    pub rebuilt: bool,
    pub prompt_digests: Option<[String; 3]>,
}

const MESSAGE_COLUMNS: &str =
    "m.id,m.turn_id,m.source,m.text,m.reasoning,m.metadata_json,m.queued,m.created_at";
fn message(db: &Connection, id: i64) -> Result<HubMessage> {
    Ok(db.query_row(
        &format!("SELECT {MESSAGE_COLUMNS} FROM messages m WHERE id=?1"),
        [id],
        row,
    )?)
}
fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<HubMessage> {
    Ok(HubMessage {
        id: r.get(0)?,
        turn_id: r.get(1)?,
        source: r.get(2)?,
        text: r.get(3)?,
        reasoning: r.get(4)?,
        metadata: r
            .get::<_, Option<String>>(5)?
            .map(|s| crate::parse_json(s, 5))
            .transpose()?,
        queued: r.get(6)?,
        created_at: r.get(7)?,
    })
}
fn publish(db: &Connection, id: i64) -> Result<()> {
    Store::append_change(
        db,
        ChangeTopic::Message,
        &id.to_string(),
        &serde_json::to_value(message(db, id)?)?,
    )?;
    Ok(())
}

fn insert_hub_input(
    db: &Connection,
    session: &str,
    intent: &str,
    source: &str,
    text: &str,
    metadata: Option<String>,
    queued_flag: i64,
) -> Result<HubMessage> {
    db.execute(
        "INSERT INTO messages(session_id,source,text,metadata_json,queued,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
        params![session, source, text, metadata, queued_flag, now(db)?],
    )?;
    let id = db.last_insert_rowid();
    db.execute(
        "INSERT INTO hub_input_requests(session_id,request_id,message_id) VALUES(?1,?2,?3)",
        params![session, intent, id],
    )?;
    publish(db, id)?;
    message(db, id)
}

/// The `metadata_json.kind` the host writes on a message it observed rather than
/// received from the person: an external PR comment, a review, a CI result.
pub const HOST_OBSERVATION_KIND: &str = "scm_observation";

fn default_lead_merge_verified_by() -> String {
    "ancestor".to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadMergeRunEvidence {
    pub run_id: String,
    pub result_sha: String,
    #[serde(default = "default_lead_merge_verified_by")]
    pub verified_by: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeadMergeCandidate {
    pub run: LeadMergeRunEvidence,
    pub base_sha: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadMergeSettlement {
    pub ticket_id: String,
    pub merged_sha: String,
    pub merger: String,
    pub verified_at: String,
    pub runs: Vec<LeadMergeRunEvidence>,
}

impl Store {
    pub fn project_hub(&self, repo_cwd: &str, name_if_new: &str) -> Result<(String, bool)> {
        self.open_project_hub(repo_cwd, name_if_new, true)
    }

    /// A background mesh admission is not an explicit re-registration.
    pub fn mesh_project_hub(&self, repo_cwd: &str) -> Result<(String, bool)> {
        self.open_project_hub(repo_cwd, "Hub", false)
    }

    fn open_project_hub(
        &self,
        repo_cwd: &str,
        name_if_new: &str,
        register: bool,
    ) -> Result<(String, bool)> {
        let repo = repo_cwd.to_owned();
        let name = name_if_new.to_owned();
        self.write(move |db| {
            if let Some(id) = db.query_row("SELECT id FROM sessions WHERE role='hub' AND repo_cwd=?1", [&repo], |r| r.get(0)).optional()? {
                return Ok((id, false));
            }
            if register {
                // The fence outlives cleanup until explicit registration. Never
                // release an unfinished deletion or revive old session IDs.
                db.execute("DELETE FROM project_deletions WHERE repo_cwd=?1 AND inventory IS NULL", [&repo])?;
            }
            let stamp = now(db)?;
            db.execute("INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('builtin-hub','Local hub','codex_cli','[]',?1)", [&stamp])?;
            let id = crate::new_id('s');
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES(?1,?2,'hub',?3,'builtin-hub','default',?4)", params![id, name, repo, stamp])?;
            Store::append_change(db, ChangeTopic::Inbox, &id, &json!({"id":id,"name":name,"role":"hub","repo_cwd":repo,"profile_id":"builtin-hub","provider_model":"default","vendor":null,"rolling_summary":"","agent_thread_id":null,"created_at":stamp}))?;
            Ok((id, true))
        })
    }
    /// Automatic completion needs a recorded delivery, not merely a lack of active work.
    pub fn auto_close_ticket_if_settled(&self, ticket: &str) -> Result<Option<TicketIntent>> {
        self.close_after_delivery(ticket, None)
    }

    pub fn auto_close_ticket_for_gate(&self, gate: &polyclave_proto::PrGateDto) -> Result<()> {
        self.close_after_delivery(
            &gate.ticket_id,
            Some((gate.id.clone(), gate.head_sha.clone())),
        )?;
        Ok(())
    }

    fn close_after_delivery(
        &self,
        ticket: &str,
        trigger: Option<(String, String)>,
    ) -> Result<Option<TicketIntent>> {
        let ticket = ticket.to_owned();
        self.write(move |db| {
            let (id, head) = trigger.unzip();
            // A stale callback, unconfirmed dispatch or a cancelled ticket cannot
            // supply a completion. Use the persisted owner and PR, not callback text.
            let delivery: Option<(Option<u32>, bool)> = db
                .query_row(
                    "SELECT g.pr_number, g.result_published_sha IS NOT NULL
                     FROM pr_gates g JOIN tickets t ON t.id=g.ticket_id
                     JOIN runs r ON r.id=g.run_id AND r.ticket_id=t.id
                                 AND r.hub_session_id=t.hub_session_id AND r.repo_cwd=t.repo_cwd
                     WHERE t.id=?1 AND t.status IN ('active','proposed','blocked_on_user')
                       AND g.status='merged' AND g.merger_anomaly IS NULL
                       AND (?2 IS NULL OR (g.id=?2 AND g.head_sha=?3))
                       AND NOT EXISTS (SELECT 1 FROM pr_gates
                                       WHERE ticket_id=t.id AND merger_anomaly IS NOT NULL)
                       AND NOT EXISTS (SELECT 1 FROM remote_dispatches
                                       WHERE ticket_id=t.id AND outcome IN ('reserved','admitted','unreachable'))
                     ORDER BY g.rowid DESC LIMIT 1",
                    params![ticket, id, head],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((number, published)) = delivery else {
                return Ok(None);
            };
            match Self::ensure_ticket_close(db, &ticket, "done") {
                Err(Error::Refused(_)) => return Ok(None),
                result => result?,
            }

            db.execute(
                "UPDATE tickets SET status='done',blocked_reason=NULL,updated_at=?2 WHERE id=?1",
                params![ticket, now(db)?],
            )?;
            let closed = publish_ticket(db, &ticket)?;
            let reason = if published {
                "local result branch published; not integrated".to_owned()
            } else {
                number.map_or_else(|| "gate merged".to_owned(), |n| format!("PR #{n} merged"))
            };
            // This is the durable input queue, not a send: consumers only see it
            // after commit. A failure rolls back both events and the status change.
            insert_hub_input(
                db,
                &closed.hub,
                &format!("ticket:{ticket}:closed"),
                "host",
                &format!("Ticket {ticket} closed: {reason}"),
                Some(json!({"kind": HOST_OBSERVATION_KIND}).to_string()),
                1,
            )?;
            Ok(Some(closed))
        })
    }

    pub fn hub_enqueue(&self, session: &str, intent: &str, text: &str) -> Result<HubMessage> {
        // The legacy Council producer uses this reserved observation key.
        // Only demote here; request names and displayed text never grant access.
        if let Some(id) = intent
            .strip_prefix("council:")
            .and_then(|v| v.strip_suffix(":awaiting"))
        {
            let metadata = json!({"kind":HOST_OBSERVATION_KIND,"sender":"council","council_id":id});
            return self.enqueue_hub_message("host", Some(metadata), session, intent, text, true);
        }
        self.enqueue_hub_message("user", None, session, intent, text, true)
    }

    pub fn hub_enqueue_with_metadata(
        &self,
        session: &str,
        intent: &str,
        text: &str,
        metadata: Option<Value>,
    ) -> Result<HubMessage> {
        let item =
            self.enqueue_hub_message("user", metadata.clone(), session, intent, text, true)?;
        if item.source != "user" || item.metadata != metadata {
            return Err(Error::ConflictError);
        }
        Ok(item)
    }

    /// A relay by itself is a non-dispatching observation, not a human action.
    pub fn hub_record_basis(&self, session: &str, intent: &str, text: &str) -> Result<HubMessage> {
        self.record_unqueued_observation(
            session,
            intent,
            text,
            json!({"kind":HOST_OBSERVATION_KIND,"sender":"lead"}),
        )
    }

    /// A reference is available as history to the next actual request. It
    /// never queues work, wakes a provider, or acts as a user instruction.
    pub fn hub_record_reference(
        &self,
        session: &str,
        intent: &str,
        text: &str,
    ) -> Result<HubMessage> {
        self.record_unqueued_observation(
            session,
            intent,
            text,
            json!({"kind":"user_reference","sender":"user"}),
        )
    }

    /// Called only by the local owner endpoint. Retain the Lead's own summary
    /// separately from any original input and bind this action to one exact scope.
    pub fn hub_record_lead_action(
        &self,
        session: &str,
        intent: &str,
        text: &str,
        scope: Value,
        origin: Option<i64>,
    ) -> Result<HubMessage> {
        if scope.to_string().len() > 18_432 || !scope.is_object() {
            return Err(Error::Invalid("invalid ticket scope"));
        }
        if let Some(id) = origin {
            self.read(|db| user_basis(ticket_input(db, session, id)?, &scope, false).map(|_| ()))?;
        }
        let metadata = json!({"kind":HOST_OBSERVATION_KIND,"sender":"lead",
            "ticket_scope":scope,"origin_message_id":origin});
        self.record_unqueued_observation(session, intent, text, metadata)
    }

    fn record_unqueued_observation(
        &self,
        session: &str,
        intent: &str,
        text: &str,
        metadata: Value,
    ) -> Result<HubMessage> {
        let item =
            self.enqueue_hub_message("host", Some(metadata.clone()), session, intent, text, false)?;
        if item.source != "host"
            || item.queued
            || item.turn_id.is_some()
            || item.metadata.as_ref() != Some(&metadata)
        {
            return Err(Error::ConflictError);
        }
        Ok(item)
    }

    /// Queues something the host observed — an external PR comment, a review, a
    /// CI failure — rather than something the person wrote. It is stored with
    /// `source='host'`, so the Hub still reads it but it can never pass for the
    /// user's own words or stand as a Ticket's basis message.
    pub fn hub_enqueue_external(
        &self,
        session: &str,
        intent: &str,
        text: &str,
    ) -> Result<HubMessage> {
        // Marked so a provider can tell the model this is an observation, not the
        // person writing.
        self.enqueue_hub_message(
            "host",
            Some(serde_json::json!({"kind": HOST_OBSERVATION_KIND})),
            session,
            intent,
            text,
            true,
        )
    }

    /// The checkout a Run works in. It is also the key of that repository's
    /// admission policy.
    pub fn run_repo_cwd(&self, run: &str) -> Result<Option<String>> {
        let run = run.to_owned();
        self.read(move |db| {
            Ok(db
                .query_row("SELECT repo_cwd FROM runs WHERE id=?1", [&run], |r| {
                    r.get(0)
                })
                .optional()?)
        })
    }

    fn enqueue_hub_message(
        &self,
        source: &str,
        metadata: Option<Value>,
        session: &str,
        intent: &str,
        text: &str,
        queued: bool,
    ) -> Result<HubMessage> {
        if intent.is_empty()
            || intent.len() > 256
            || text.trim().is_empty()
            || text.len() > 256 * 1024
        {
            return Err(Error::Invalid("invalid Hub input"));
        }
        let (session, intent, text) = (session.to_owned(), intent.to_owned(), text.to_owned());
        let source = source.to_owned();
        self.write(move|db|{
            let role:Option<String>=db.query_row("SELECT role FROM sessions WHERE id=?1",[&session],|r|r.get(0)).optional()?;
            if !matches!(role.as_deref(),Some("hub"|"manager")){return Err(Error::NotFound);}
            let old:Option<i64>=db.query_row("SELECT message_id FROM hub_input_requests WHERE session_id=?1 AND request_id=?2",
                params![session,intent],|r|r.get(0)).optional()?;
            if let Some(id) = old {
                let item = message(db, id)?;
                // Claim atomically swaps queued for a turn ID; recovery reverses
                // that swap. Only basis-only requests have neither, even on old ledgers.
                let for_delivery = item.queued || item.turn_id.is_some();
                if item.text != text
                    || item.source != source
                    || item.metadata != metadata
                    || for_delivery != queued
                {
                    return Err(Error::ConflictError);
                }
                return Ok(item);
            }
            let metadata = metadata.map(|m| m.to_string());
            let queued_flag = i64::from(queued);
            insert_hub_input(db, &session, &intent, &source, &text, metadata, queued_flag)
        })
    }

    pub fn hub_api_history(
        &self,
        session: &str,
        profile: &str,
        exclude: i64,
    ) -> Result<Vec<ApiHistoryRow>> {
        self.read(|db| {
            let mut q = db.prepare(&format!(
                "SELECT {MESSAGE_COLUMNS},
                COALESCE(m.provider_label=?2,0),
                CASE WHEN m.provider_label=?2 THEN a.transcript_json ELSE NULL END
                FROM messages m LEFT JOIN hub_api_replay a ON a.message_id=m.id
                WHERE m.session_id=?1 AND m.id!=?3 AND m.queued=0
                AND NOT EXISTS(SELECT 1 FROM hub_input_holds h WHERE h.message_id=m.id)
                ORDER BY m.id"
            ))?;
            let rows = q
                .query_map(params![session, profile, exclude], |r| {
                    let mut message = row(r)?;
                    let same_profile: bool = r.get(8)?;
                    if !same_profile {
                        message.reasoning = None;
                    }
                    Ok(ApiHistoryRow {
                        message,
                        same_profile,
                        replay: r
                            .get::<_, Option<String>>(9)?
                            .map(|s| crate::parse_json(s, 9))
                            .transpose()?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    pub fn hub_messages(&self, session: &str) -> Result<Vec<HubMessage>> {
        self.read(|db| {
            let mut q = db.prepare(&format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages m WHERE session_id=?1 ORDER BY id"
            ))?;
            let messages = q
                .query_map([session], row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(messages)
        })
    }

    pub fn hub_claim(&self, session: &str, host: &str, boot: &str) -> Result<Option<HubTurn>> {
        let (session, host, boot) = (session.to_owned(), host.to_owned(), boot.to_owned());
        self.write(move|db|{
            let (role,profile,model,repo,summary):(String,String,String,String,String)=db.query_row(
                "SELECT role,profile_id,provider_model,repo_cwd,rolling_summary FROM sessions WHERE id=?1",[&session],
                |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?.ok_or(Error::NotFound)?;
            if !matches!(role.as_str(),"hub"|"manager"){return Err(Error::ConflictError);}
            if db.query_row("SELECT EXISTS(SELECT 1 FROM turns WHERE session_id=?1 AND (status='running' OR writer_check='possible') AND run_id IS NULL AND mode!='consult')",
                [&session],|r|r.get::<_,bool>(0))?{return Err(Error::BusyError);}
            let mut q = db.prepare("SELECT id FROM messages WHERE session_id=?1 AND source IN ('user','host') AND queued=1
                AND turn_id IS NULL ORDER BY id")?;
            let input_ids = q.query_map([&session], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            if input_ids.is_empty() { return Ok(None); }
            let key=uuid::Uuid::new_v4().simple().to_string();
            db.execute("INSERT INTO turns(session_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                VALUES(?1,?2,'running','prepared',?3,?4,?5,?6)",params![session,role,host,boot,key,now(db)?])?;
            let id=db.last_insert_rowid();
            db.execute("INSERT INTO hub_turn_profiles(turn_id,profile_id) VALUES(?1,?2)",params![id,profile])?;
            let mut inputs = Vec::with_capacity(input_ids.len());
            for msg_id in input_ids {
                db.execute("UPDATE messages SET turn_id=?2,queued=0 WHERE id=?1",params![msg_id,id])?;
                publish(db,msg_id)?;
                inputs.push(message(db,msg_id)?);
            }
            let input = inputs[0].clone();
            Ok(Some(HubTurn{id,session,profile,model,repo,summary,input,inputs,mcp_token:key}))
        })
    }

    pub fn hub_authorize(&self, turn: i64, process: Option<(u32, String)>) -> Result<()> {
        self.authorize_hub_turn(turn, process, false)
    }

    /// Authorize an API Hub turn whose `request_send` and `tool_call` effects
    /// are durably recorded in `hub_api_turn_events`, allowing crash recovery
    /// to requeue it as `never_started` only when no durable effect, receipt,
    /// or hold exists.
    pub fn hub_authorize_api(&self, turn: i64) -> Result<()> {
        self.authorize_hub_turn(turn, None, true)
    }

    fn authorize_hub_turn(
        &self,
        turn: i64,
        process: Option<(u32, String)>,
        api_effect_tracked: bool,
    ) -> Result<()> {
        self.write(move|db|{
            let (pid,start)=process.map(|(pid,start)|(Some(pid.to_string()),Some(start))).unwrap_or_default();
            if db.execute("UPDATE turns SET phase='authorized',os_proc_id=?2,proc_started_at=?3,api_effect_tracked=?4
                WHERE id=?1 AND phase='prepared' AND status='running' AND mode IN ('hub','manager')",params![turn,pid,start,api_effect_tracked as i64])?!=1 {
                return Err(Error::ConflictError);
            }
            Store::append_change(
                db,
                ChangeTopic::Turn,
                &turn.to_string(),
                &json!({"id": turn, "status": "running", "phase": "authorized"}),
            )?;
            Ok(())
        })?;
        self.clear_hub_mcp_activity(turn);
        self.record_hub_turn_activity(turn);
        Ok(())
    }

    /// Snapshot each delivered message individually. A queued input may have a
    /// lower ID than an assistant reply and must not be skipped by a high cursor.
    pub fn hub_delta(&self, claim: &HubTurn, rebuild: bool) -> Result<ThreadDelta> {
        self.read(|db|{
            let state = if rebuild { None } else {
                db.query_row(
                    "SELECT h.agent_thread_id,h.last_synced_msg_id,p.digests_json FROM hub_provider_threads h
                     LEFT JOIN hub_prompt_revisions p ON p.session_id=h.session_id AND p.profile_id=h.profile_id
                        AND p.handle=h.agent_thread_id AND p.model=?3
                     WHERE h.session_id=?1 AND h.profile_id=?2",
                    params![claim.session,claim.profile,claim.model],
                    |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,Option<String>>(2)?))
                ).optional()?
            };
            let delta=state.is_some();
            let mut q=db.prepare(&format!("SELECT {MESSAGE_COLUMNS} FROM messages m WHERE m.session_id=?1 AND m.queued=0
                AND NOT EXISTS(SELECT 1 FROM hub_input_holds h WHERE h.message_id=m.id)
                AND (NOT ?3 OR NOT EXISTS (SELECT 1 FROM hub_thread_ack a WHERE a.session_id=?1 AND a.profile_id=?2 AND a.message_id=m.id))
                ORDER BY m.id"))?;
            let messages=q.query_map(params![claim.session,claim.profile,delta],row)?.collect::<rusqlite::Result<_>>()?;
            Ok(match state{
                Some((handle,last_synced,digests))=>ThreadDelta{
                    handle:Some(handle),last_synced,messages,
                    prompt_digests:digests.and_then(|v|serde_json::from_str(&v).ok()),
                },
                None=>ThreadDelta{handle:None,last_synced:0,messages,prompt_digests:None},
            })
        })
    }

    pub fn hub_record_handle(
        &self,
        session: &str,
        profile: &str,
        turn: i64,
        handle: &str,
    ) -> Result<()> {
        let (session, profile, handle) =
            (session.to_owned(), profile.to_owned(), handle.to_owned());
        self.write(move|db|{
            let valid=db.query_row("SELECT EXISTS(SELECT 1 FROM turns WHERE id=?1 AND session_id=?2 AND status='running' AND phase='authorized')",
                params![turn,session],|r|r.get::<_,bool>(0))?;
            if !valid{return Err(Error::ConflictError);}
            db.execute("INSERT INTO hub_provider_threads(session_id,profile_id,agent_thread_id,last_synced_msg_id,updated_at)
                VALUES(?1,?2,?3,0,?4) ON CONFLICT(session_id,profile_id) DO NOTHING",params![session,profile,handle,now(db)?])?;
            Ok(())
        })
    }

    /// Durably record before the first HTTP request of an API Hub turn leaves
    /// the host so replay decisions never rely on the error variant alone.
    pub fn hub_record_api_request_send(&self, turn: i64) -> Result<()> {
        self.write(move |db| {
            let valid: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE id=?1 AND mode IN ('hub','manager') AND status='running' AND phase='authorized')",
                [turn],
                |r| r.get(0),
            )?;
            if !valid {
                return Err(Error::ConflictError);
            }
            let already: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM hub_api_turn_events WHERE turn_id=?1 AND kind='request_send')",
                [turn],
                |r| r.get(0),
            )?;
            if !already {
                db.execute(
                    "INSERT INTO hub_api_turn_events(turn_id,kind,created_at) VALUES(?1,'request_send',?2)",
                    params![turn, now(db)?],
                )?;
            }
            Ok(())
        })
    }

    /// Durably record each tool call of an API Hub turn before it runs so a
    /// later round failure never requeues the turn or repeats the tool call.
    pub fn hub_record_api_tool_call(
        &self,
        turn: i64,
        tool_call_id: &str,
        tool_name: &str,
    ) -> Result<()> {
        let tool_call_id = tool_call_id.to_owned();
        let tool_name = tool_name.to_owned();
        self.write(move |db| {
            let valid: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE id=?1 AND mode IN ('hub','manager') AND status='running' AND phase='authorized')",
                [turn],
                |r| r.get(0),
            )?;
            if !valid {
                return Err(Error::ConflictError);
            }
            db.execute(
                "INSERT INTO hub_api_turn_events(turn_id,kind,tool_call_id,tool_name,created_at) VALUES(?1,'tool_call',?2,?3,?4)",
                params![turn, tool_call_id, tool_name, now(db)?],
            )?;
            Ok(())
        })
    }

    /// True once an API Hub turn has durably recorded a provider send or tool call.
    pub fn hub_turn_has_api_effect(&self, turn: i64) -> Result<bool> {
        self.read(move |db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM hub_api_turn_events WHERE turn_id=?1)",
                [turn],
                |r| r.get(0),
            )?)
        })
    }

    /// The transport can clean up its temporary release evidence on failure
    /// only after we have durably recorded that these inputs may have escaped.
    /// The daemon will settle the turn (or recover it on the next startup).
    pub fn hub_hold_unsettled_inputs(&self, turn: i64) -> Result<()> {
        self.write(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO hub_input_holds(message_id,delivery)
                 SELECT m.id,'unknown' FROM messages m JOIN turns t ON m.turn_id=t.id
                 WHERE t.id=?1 AND t.mode IN ('hub','manager') AND t.phase='authorized'
                 AND t.status='running' AND m.queued=0 AND m.source IN ('user','host')",
                [turn],
            )?;
            Ok(())
        })
    }

    /// Only a positive native turn completion on the observed thread is a
    /// receipt. Record it before waiting for the CLI to exit; initialization,
    /// text deltas, tool activity and a successful pipe write are not receipts.
    pub fn hub_confirm_native_inputs(&self, claim: &HubTurn, handle: &str) -> Result<()> {
        let turn = claim.id;
        let handle = handle.to_owned();
        self.write(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO hub_thread_ack(session_id,profile_id,message_id)
                 SELECT t.session_id,p.profile_id,m.id FROM turns t
                 JOIN hub_turn_profiles p ON p.turn_id=t.id
                 JOIN hub_provider_threads h ON h.session_id=t.session_id AND h.profile_id=p.profile_id
                 JOIN messages m ON m.turn_id=t.id AND m.session_id=t.session_id
                 WHERE t.id=?1 AND t.phase='authorized' AND t.status='running' AND t.mcp_revoked=0
                 AND h.agent_thread_id=?2 AND m.queued=0 AND m.source IN ('user','host')",
                params![turn, handle],
            )?;
            Ok(())
        })
    }

    /// A provider explicitly refused to open the native thread. Rebuild under
    /// a new launch grant without duplicating the user's canonical message.
    pub fn hub_replace_missing_turn(&self, mut claim: HubTurn) -> Result<HubTurn> {
        let old_turn_id = claim.id;
        let replaced = self.write(move|db|{
            let key=uuid::Uuid::new_v4().simple().to_string();
            if db.execute("UPDATE turns SET status='failed',end_reason='exit',writer_check='excluded',
                mcp_revoked=1,ended_at=?2 WHERE id=?1 AND status='running'",params![claim.id,now(db)?])?!=1 {
                return Err(Error::ConflictError);
            }
            // The missing handle is not a valid sync point for the new grant.
            // Make discovery of its replacement durable even if this turn crashes.
            db.execute("DELETE FROM hub_thread_ack WHERE session_id=?1 AND profile_id=?2",params![claim.session,claim.profile])?;
            db.execute("DELETE FROM hub_provider_threads WHERE session_id=?1 AND profile_id=?2",params![claim.session,claim.profile])?;
            db.execute("INSERT INTO turns(session_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                SELECT session_id,mode,'running','prepared',host_instance_id,boot_epoch,?2,?3 FROM turns WHERE id=?1",
                params![claim.id,key,now(db)?])?;
            claim.id=db.last_insert_rowid();
            claim.mcp_token=key;
            db.execute("INSERT INTO hub_turn_profiles(turn_id,profile_id) VALUES(?1,?2)",params![claim.id,claim.profile])?;
            let mut refreshed = Vec::with_capacity(claim.inputs.len().max(1));
            let ids: Vec<i64> = if claim.inputs.is_empty() {
                vec![claim.input.id]
            } else {
                claim.inputs.iter().map(|m| m.id).collect()
            };
            for msg_id in ids {
                db.execute("UPDATE messages SET turn_id=?2 WHERE id=?1",params![msg_id,claim.id])?;
                publish(db,msg_id)?;
                refreshed.push(message(db,msg_id)?);
            }
            claim.input = refreshed[0].clone();
            claim.inputs = refreshed;
            Ok(claim)
        })?;
        self.clear_hub_mcp_activity(old_turn_id);
        Ok(replaced)
    }

    pub fn hub_finish(&self, claim: HubTurn, reply: HubCompletion) -> Result<HubMessage> {
        self.finish_hub(claim, reply, None)
    }
    pub fn hub_finish_api(
        &self,
        claim: HubTurn,
        reply: HubCompletion,
        replay: Value,
    ) -> Result<HubMessage> {
        if !replay.is_array() || replay.to_string().len() > 8 * 1024 * 1024 {
            return Err(Error::Invalid("invalid API replay transcript"));
        }
        self.finish_hub(claim, reply, Some(replay))
    }
    fn finish_hub(
        &self,
        claim: HubTurn,
        reply: HubCompletion,
        replay: Option<Value>,
    ) -> Result<HubMessage> {
        let turn_id = claim.id;
        let msg = self.write(move|db|{
            if db.execute("UPDATE turns SET status='completed',end_reason='exit',writer_check='excluded',mcp_revoked=1,ended_at=?2
                WHERE id=?1 AND status='running' AND phase='authorized'",params![claim.id,now(db)?])?!=1{
                return Err(Error::ConflictError);
            }
            db.execute("INSERT INTO messages(session_id,turn_id,source,provider_label,text,reasoning,metadata_json,created_at)
                VALUES(?1,?2,'agent',?3,?4,?5,?6,?7)",params![claim.session,claim.id,claim.profile,reply.text,
                reply.reasoning,reply.metadata.map(|v|v.to_string()),now(db)?])?;
            let id=db.last_insert_rowid();
            if let Some(replay)=replay{
                db.execute("INSERT INTO hub_api_replay(message_id,transcript_json) VALUES(?1,?2)",params![id,replay.to_string()])?;
            }
            if let Some(thread)=reply.native_thread {
                if reply.rebuilt {
                    db.execute("DELETE FROM hub_thread_ack WHERE session_id=?1 AND profile_id=?2",params![claim.session,claim.profile])?;
                }
                db.execute("INSERT INTO hub_provider_threads(session_id,profile_id,agent_thread_id,last_synced_msg_id,updated_at)
                    VALUES(?1,?2,?3,?4,?5) ON CONFLICT(session_id,profile_id) DO UPDATE
                    SET agent_thread_id=excluded.agent_thread_id,last_synced_msg_id=excluded.last_synced_msg_id,updated_at=excluded.updated_at",
                    params![claim.session,claim.profile,thread,id,now(db)?])?;
                // Publish only with the successful turn and the exact thread,
                // not when a prompt is assembled or a process is released.
                if let Some(digests) = reply.prompt_digests {
                    db.execute("INSERT INTO hub_prompt_revisions(session_id,profile_id,handle,model,digests_json)
                        VALUES(?1,?2,?3,?4,?5) ON CONFLICT(session_id,profile_id) DO UPDATE
                        SET handle=excluded.handle,model=excluded.model,digests_json=excluded.digests_json",
                        params![claim.session,claim.profile,thread,claim.model,serde_json::to_string(&digests)?])?;
                } else {
                    db.execute("DELETE FROM hub_prompt_revisions WHERE session_id=?1 AND profile_id=?2",
                        params![claim.session,claim.profile])?;
                }
                for delivered in reply.delivered.into_iter().chain([id]){
                    db.execute("INSERT OR IGNORE INTO hub_thread_ack(session_id,profile_id,message_id)
                        SELECT ?1,?2,id FROM messages WHERE id=?3 AND session_id=?1 AND queued=0",params![claim.session,claim.profile,delivered])?;
                }
            }
            publish(db,id)?;
            message(db,id)
        })?;
        self.clear_hub_mcp_activity(turn_id);
        Ok(msg)
    }

    pub fn hub_end_without_reply(&self, turn: i64, reason: &str) -> Result<()> {
        if !matches!(
            reason,
            "never_started" | "cancel" | "host_lost" | "exit" | "dispatch_closed"
        ) {
            return Err(Error::Invalid("invalid Hub end reason"));
        }
        let reason = reason.to_owned();
        self.write(move |db| end_without_reply(db, turn, &reason, false))?;
        self.clear_hub_mcp_activity(turn);
        Ok(())
    }

    /// Worker recovery has already classified and cleared the actual release markers.
    pub fn hub_recover_inputs(&self) -> Result<()> {
        let cleared = self.write(|db| {
            let mut q = db.prepare("SELECT t.id,t.end_reason FROM turns t WHERE t.mode IN ('hub','manager') AND
                t.end_reason IN ('never_started','host_lost') AND NOT EXISTS (SELECT 1 FROM hub_input_recovery a WHERE a.turn_id=t.id)
                ORDER BY t.id")?;
            let stale = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let mut ids = Vec::with_capacity(stale.len());
            for (turn, why) in stale {
                end_without_reply(db, turn, &why, true)?;
                ids.push(turn);
            }
            Ok(ids)
        })?;
        for turn in cleared {
            self.clear_hub_mcp_activity(turn);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_stop_unknown(
        &self,
        source: &str,
        turn_id: Option<i64>,
        session_id: Option<&str>,
        repo_cwd: Option<&str>,
        boot_epoch: &str,
        identity: Option<(u32, &str)>,
        reason: &str,
    ) -> Result<i64> {
        if !matches!(source, "hub_turn" | "one_shot") {
            return Err(Error::Invalid("invalid stop_unknown source"));
        }
        let source = source.to_owned();
        let session_id = session_id.map(str::to_owned);
        let repo_cwd = repo_cwd.map(str::to_owned);
        let boot_epoch = boot_epoch.to_owned();
        let (os_proc_id, proc_started_at) = identity
            .map(|(pid, started)| (Some(pid.to_string()), Some(started.to_owned())))
            .unwrap_or((None, None));
        let reason = reason.to_owned();
        self.write(move |db| {
            let stamp = now(db)?;
            db.execute(
                "INSERT INTO stop_unknown_processes(source,turn_id,session_id,repo_cwd,boot_epoch,os_proc_id,proc_started_at,reason,created_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    source,
                    turn_id,
                    session_id,
                    repo_cwd,
                    boot_epoch,
                    os_proc_id,
                    proc_started_at,
                    reason,
                    stamp,
                ],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    pub fn pending_stop_unknown(&self) -> Result<Vec<StopUnknownProcess>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id,source,turn_id,session_id,repo_cwd,boot_epoch,os_proc_id,proc_started_at,reason,created_at
                 FROM stop_unknown_processes
                 WHERE cleared_at IS NULL
                 ORDER BY id ASC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(StopUnknownProcess {
                        id: r.get(0)?,
                        source: r.get(1)?,
                        turn_id: r.get(2)?,
                        session_id: r.get(3)?,
                        repo_cwd: r.get(4)?,
                        boot_epoch: r.get(5)?,
                        os_proc_id: r.get(6)?,
                        proc_started_at: r.get(7)?,
                        reason: r.get(8)?,
                        created_at: r.get(9)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn clear_stop_unknown(&self, id: i64, clear_turn: bool) -> Result<bool> {
        self.write(move |db| {
            let turn_id: Option<i64> = db
                .query_row(
                    "SELECT turn_id FROM stop_unknown_processes WHERE id=?1 AND cleared_at IS NULL",
                    [id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            let stamp = now(db)?;
            let changed = db.execute(
                "UPDATE stop_unknown_processes SET cleared_at=?2 WHERE id=?1 AND cleared_at IS NULL",
                params![id, stamp],
            )?;
            if changed > 0 && clear_turn {
                if let Some(tid) = turn_id {
                    let turn_changed = db.execute(
                        "UPDATE turns SET writer_check='excluded'
                         WHERE id=?1 AND status!='running' AND writer_check='possible'",
                        [tid],
                    )?;
                    if turn_changed > 0 {
                        Store::append_change(
                            db,
                            ChangeTopic::Turn,
                            &tid.to_string(),
                            &json!({"id": tid, "writer_check": "excluded"}),
                        )?;
                    }
                }
            }
            Ok(changed > 0)
        })
    }

    pub fn session_has_possible_writer(&self, session: &str) -> Result<bool> {
        let session = session.to_owned();
        self.read(move |db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE session_id=?1 AND writer_check='possible' AND run_id IS NULL AND mode!='consult')",
                [&session],
                |r| r.get(0),
            )?)
        })
    }
}

fn end_without_reply(db: &Connection, turn: i64, reason: &str, recovered: bool) -> Result<()> {
    let inserted = db.execute(
        "INSERT OR IGNORE INTO hub_input_recovery(turn_id) SELECT id FROM turns
        WHERE id=?1 AND mode IN ('hub','manager') AND (status='running' OR ?2)",
        params![turn, recovered],
    )?;
    if inserted == 0 {
        return Ok(());
    }
    // Check the turn's durable effects before deciding whether inputs may replay.
    // A legacy recovered turn (api_effect_tracked=0) with phase='authorized'
    // and os_proc_id IS NULL predates durable API effect tracking, so absence
    // of events cannot prove nothing was sent; treat it conservatively as
    // host_lost. A tracked API turn (api_effect_tracked=1) with no durable
    // send/tool event, native receipt, or unsettled hold proves nothing went
    // out and may requeue as never_started even on crash recovery.
    let uncertain_start: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_api_turn_events WHERE turn_id=t.id)
             OR EXISTS(SELECT 1 FROM messages m JOIN hub_thread_ack a ON a.message_id=m.id WHERE m.turn_id=t.id)
             OR EXISTS(SELECT 1 FROM messages m JOIN hub_input_holds h ON h.message_id=m.id WHERE m.turn_id=t.id)
             OR (?2 AND ?3='never_started' AND t.phase='authorized' AND t.os_proc_id IS NULL AND t.api_effect_tracked=0)
         FROM turns t WHERE t.id=?1",
        params![turn, recovered, reason],
        |r| r.get(0),
    )?;
    let effective_reason = if reason == "never_started" && uncertain_start {
        "host_lost"
    } else {
        reason
    };
    if !recovered {
        let status = match effective_reason {
            "exit" => "failed",
            "cancel" => "cancelled",
            _ => "interrupted",
        };
        db.execute("UPDATE turns SET status=?2,end_reason=?3,mcp_revoked=1,writer_check='excluded',ended_at=?4 WHERE id=?1",
            params![turn,status,effective_reason,now(db)?])?;
    } else if effective_reason != reason {
        db.execute(
            "UPDATE turns SET end_reason=?2 WHERE id=?1",
            params![turn, effective_reason],
        )?;
    }
    let mut q = db.prepare(
        "SELECT id FROM messages WHERE turn_id=?1 AND source IN ('user','host')
         AND NOT (
             CASE
                 WHEN metadata_json IS NOT NULL AND json_valid(metadata_json)
                     THEN COALESCE(json_extract(metadata_json,'$.kind'),'')='hub_error'
                 ELSE 0
             END
         ) ORDER BY id",
    )?;
    let ids = q
        .query_map([turn], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !uncertain_start && matches!(effective_reason, "never_started" | "dispatch_closed") {
        for id in ids {
            db.execute(
                "UPDATE messages SET queued=1,turn_id=NULL WHERE id=?1",
                [id],
            )?;
            publish(db, id)?;
        }
    } else if !ids.is_empty() {
        // A native update might have been consumed before interruption. In
        // particular, reverting to the prior policy must not skip its refresh.
        db.execute(
            "DELETE FROM hub_prompt_revisions WHERE session_id=(SELECT session_id FROM turns WHERE id=?1)
             AND profile_id=(SELECT profile_id FROM hub_turn_profiles WHERE turn_id=?1)",
            [turn],
        )?;
        let mut unknown = false;
        for id in &ids {
            let confirmed = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM hub_thread_ack a
                 JOIN hub_turn_profiles p ON p.turn_id=?1 AND p.profile_id=a.profile_id
                 WHERE a.message_id=?2)",
                params![turn, id],
                |r| r.get::<_, bool>(0),
            )?;
            unknown |= !confirmed;
            db.execute(
                "INSERT INTO hub_input_holds(message_id,delivery) VALUES(?1,?2)
                 ON CONFLICT(message_id) DO UPDATE SET delivery=excluded.delivery",
                params![id, if confirmed { "consumed" } else { "unknown" }],
            )?;
        }
        let delivery = if unknown { "unknown" } else { "consumed" };
        let text = format!(
            "[Host recovery notice] The prior conversation was interrupted. \
             Input delivery: {delivery} (message IDs {ids:?}). \
             Check the original messages and any side effects before explicitly retrying. Do not repeat actions automatically."
        );
        let meta = json!({"kind":"hub_interrupted","delivery":delivery,"input_ids":ids});
        db.execute(
            "INSERT INTO messages(session_id,turn_id,source,text,metadata_json,created_at)
            SELECT session_id,id,'host',?2,?3,?4 FROM turns WHERE id=?1",
            params![turn, text, meta.to_string(), now(db)?],
        )?;
        publish(db, db.last_insert_rowid())?;
    }
    Ok(())
}

impl Store {
    pub fn register_manager(
        &self,
        hub: &str,
        profile: &str,
        model: &str,
        name: &str,
    ) -> Result<String> {
        if name.trim().is_empty() || name.len() > 120 {
            return Err(Error::Invalid("invalid advisor name"));
        }
        let (hub, profile, model, name) = (
            hub.to_owned(),
            profile.to_owned(),
            model.to_owned(),
            name.to_owned(),
        );
        self.write(move|db|{
            let repo:String=db.query_row("SELECT repo_cwd FROM sessions WHERE id=?1 AND role='hub'",[&hub],|r|r.get(0))
                .optional()?.ok_or(Error::NotFound)?;
            let (kind,models):(String,String)=db.query_row("SELECT kind,models_json FROM provider_profiles WHERE id=?1",[&profile],
                |r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or(Error::NotFound)?;
            let allowed:Vec<String>=serde_json::from_str(&models)?;
            if !allowed.contains(&model){return Err(Error::ConflictError);}
            let existing:Option<String>=db.query_row("SELECT id FROM sessions WHERE role='manager' AND repo_cwd=?1 AND profile_id=?2 AND provider_model=?3",
                params![repo,profile,model],|r|r.get(0)).optional()?;
            if let Some(id)=existing{return Ok(id);}
            let id=crate::new_id('s');
            let vendor=match kind.as_str(){"codex_cli"=>Some("codex"),"claude_cli"=>Some("claude"),"agy_cli"=>Some("agy"),"dsh_cli"=>Some("dsh"),"mcode_cli"=>Some("mcode"),_=>None};
            db.execute("INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                VALUES(?1,?2,'manager',?3,?4,?5,?6,?7)",
                params![id,name,vendor,repo,profile,model,now(db)?])?;
            Ok(id)
        })
    }
}

/// HTTP supplies an explicit action. A Hub tool can use only its own active turn.
pub enum TicketBasis {
    Message(i64),
    Turn {
        id: i64,
        repo: String,
        message: Option<i64>,
    },
}

fn ticket_input(db: &Connection, hub: &str, id: i64) -> Result<HubMessage> {
    // Pre-fix Council summaries and synthetic Lead rows were marked as "user".
    // Keep their history, but never mint a new budget from those legacy keys.
    db.query_row(
        &format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages m
        JOIN hub_input_requests i ON i.message_id=m.id AND i.session_id=m.session_id
        WHERE m.session_id=?1 AND m.id=?2 AND i.request_id NOT GLOB 'council:*:awaiting'
          AND NOT (m.source='user' AND i.request_id GLOB 'lead-ticket-*')"
        ),
        params![hub, id],
        row,
    )
    .optional()?
    .ok_or(Error::TicketMessageNotFound)
}

fn user_basis(m: HubMessage, scope: &Value, scoped: bool) -> Result<HubMessage> {
    if m.source != "user" {
        return Err(Error::TicketMessageNotFound);
    }
    // Only the authenticated user and the local reviewer have user authority.
    let meta = m.metadata.as_ref();
    if let Some(metadata) = meta {
        let fields = metadata.as_object().ok_or(Error::TicketMessageNotFound)?;
        for (key, value) in fields {
            match key.as_str() {
                "sender" if value == "reviewer" => (),
                "ticket_scope" if value == scope => (),
                _ => return Err(Error::TicketMessageNotFound),
            }
        }
    }
    if scoped && meta.is_none_or(|v| v.get("ticket_scope").is_none()) {
        return Err(Error::TicketMessageNotFound);
    }
    Ok(m)
}

fn resolve_basis(db: &Connection, hub: &str, basis: TicketBasis, scope: &Value) -> Result<i64> {
    match basis {
        TicketBasis::Message(id) => {
            let m = ticket_input(db, hub, id)?;
            if m.source == "host" && !m.queued && m.turn_id.is_none() {
                let meta = m.metadata.ok_or(Error::TicketMessageNotFound)?;
                if meta["sender"] != "lead" || meta.get("ticket_scope") != Some(scope) {
                    return Err(Error::TicketMessageNotFound);
                }
                // The authenticated Lead may also issue a scoped local action
                // without an in-app original. Its text is never user-authored.
                return match meta.get("origin_message_id") {
                    Some(Value::Null) => Ok(id),
                    Some(v) => {
                        let original = v.as_i64().ok_or(Error::TicketMessageNotFound)?;
                        user_basis(ticket_input(db, hub, original)?, scope, false).map(|m| m.id)
                    }
                    None => Err(Error::TicketMessageNotFound),
                };
            }
            user_basis(m, scope, false).map(|m| m.id)
        }
        TicketBasis::Turn { id, repo, message } => {
            // Check revocation, membership, scope and creation in the same writer
            // transaction. A coalesced turn cannot authorize from arbitrary prose.
            let (count, first): (i64, Option<i64>) = db.query_row(
                "SELECT count(*),min(m.id) FROM turns t JOIN sessions s ON s.id=t.session_id
                 JOIN messages m ON m.turn_id=t.id AND m.session_id=s.id
                 WHERE t.id=?1 AND s.id=?2 AND s.repo_cwd=?3 AND t.mode='hub'
                   AND t.status='running' AND t.phase='authorized' AND t.mcp_revoked=0",
                params![id, hub, repo],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let chosen = match (count, message) {
                (1, None) => first.ok_or(Error::TicketMessageNotFound)?,
                (n, Some(mid)) if n > 0 => mid,
                _ => return Err(Error::TicketMessageNotFound),
            };
            let m = user_basis(ticket_input(db, hub, chosen)?, scope, count > 1)?;
            if m.turn_id != Some(id) {
                return Err(Error::TicketMessageNotFound);
            }
            Ok(chosen)
        }
    }
}

/// Path rules and audit data in `mandate_json` beside the mandate itself.
const SCOPE_EXPANSIONS: &str = "scope_expansions";
const TICKET_SCOPE_KEYS: [&str; 4] = [
    "expandable_paths",
    "protected_paths",
    "forbidden_paths",
    SCOPE_EXPANSIONS,
];
const MAX_MANDATE_BYTES: usize = 16_384;
const MAX_SCOPE_AUDIT_BYTES: usize = 262_144;

/// The mandate as it was at creation, so that a repeated creation request
/// still finds its Ticket after an expansion.
fn mandate_at_creation(stored: &str) -> Result<Value> {
    let mut mandate: Value = serde_json::from_str(stored)?;
    let first = mandate
        .get(SCOPE_EXPANSIONS)
        .and_then(|all| all.get(0))
        .and_then(|first| first.get("before_paths"))
        .cloned();
    if let (Some(before), Some(fields)) = (first, mandate.as_object_mut()) {
        fields.insert("allowed_paths".into(), before);
        fields.remove(SCOPE_EXPANSIONS);
    }
    Ok(mandate)
}

#[derive(Clone, Debug, Serialize)]
pub struct ExpandedTicket {
    #[serde(flatten)]
    pub ticket: TicketIntent,
    pub before_paths: Vec<String>,
    /// The `allowed_paths` rules now in force.
    pub after_paths: Vec<String>,
    /// The newly allowed files. Empty when everything was already allowed.
    pub added_paths: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TicketIntent {
    pub id: String,
    pub hub: String,
    pub repo: String,
    pub used: u32,
    pub limit: u32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
}
impl Store {
    /// Call in the transaction changing the ticket, including a tool's combined
    /// title/status edit. Cancellation stops admissions; it never certifies delivery.
    pub fn ensure_ticket_close(
        db: &rusqlite::Transaction<'_>,
        ticket: &str,
        status: &str,
    ) -> Result<()> {
        let running: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE ticket_id=?1 AND status IN ('pending','running')
                     UNION ALL SELECT 1 FROM remote_dispatches WHERE ticket_id=?1 AND outcome='reserved')",
            [ticket], |r| r.get(0),
        )?;
        if running {
            return Err(Error::Refused(
                "this ticket still has a pending or running run".into(),
            ));
        }
        if status == "cancelled" {
            return Ok(());
        }

        // Runs are the current generation; superseded Attempts aren't extra work.
        // An explicit administrative close with no code delivery is still valid.
        // A manual acceptance, or a sibling's merge, cannot vouch for a candidate.
        // A local job merge must land the reviewed head itself. GitHub may squash,
        // so there the settlement journal of that PR and head is the proof.
        // A head that the host replayed stands for its registered source result.
        let unresolved: bool = db.query_row(
            "WITH RECURSIVE settled_job_runs(ticket_id, run_id, base_branch, job_branch, base_sha) AS (
                SELECT g.ticket_id, r.id, g.base_branch, COALESCE(g.job_branch, g.branch), r.base_sha
                FROM pr_gates g
                JOIN runs r ON r.ticket_id=g.ticket_id
                WHERE g.ticket_id=?1 AND g.kind='job_branch' AND g.status='merged'
                  AND g.merger_anomaly IS NULL
                  AND (r.result_sha=g.head_sha OR EXISTS (
                      SELECT 1 FROM ticket_replay_commits p
                      WHERE p.ticket_id=g.ticket_id AND p.replay_sha=g.head_sha
                        AND p.source_run_id=r.id AND p.source_sha=r.result_sha))
                  AND (g.merged_sha=g.head_sha OR (
                      g.scm_policy IS NOT 'local_only' AND g.merged_sha IS NOT NULL
                      AND CASE WHEN json_valid(g.settlement_json) THEN
                          json_extract(g.settlement_json,'$.head')=g.head_sha
                          AND json_extract(g.settlement_json,'$.delivery.Hosted.pr')=g.pr_number
                      ELSE 0 END))
                  AND (r.base_branch=g.base_branch OR r.base_branch=COALESCE(g.job_branch, g.branch))
                UNION
                SELECT s.ticket_id, prev.id, s.base_branch, s.job_branch, prev.base_sha
                FROM settled_job_runs s
                JOIN runs prev ON prev.ticket_id=s.ticket_id AND prev.result_sha=s.base_sha
                WHERE prev.base_branch IN (s.base_branch, s.job_branch)
                  AND prev.id != s.run_id
            )
            SELECT EXISTS(SELECT 1 FROM runs r WHERE r.ticket_id=?1 AND (
                (r.status!='done' AND (r.resolution IS NULL OR r.resolution NOT IN ('fail','confirm_failed')))
                OR (
                    r.status='done' AND (
                        (r.review_only=1 AND (r.result_source='user' OR r.resolution='accept'))
                        OR (r.review_only=0 AND r.result_sha IS NULL AND (r.result_source='user' OR r.resolution='accept'))
                        OR (r.review_only=0 AND r.result_sha IS NOT NULL AND NOT (
                            (
                                r.result_source='agent'
                                AND (r.resolution IS NULL OR r.resolution!='accept')
                                AND (
                                    EXISTS (
                                        SELECT 1 FROM pr_gates g WHERE g.ticket_id=r.ticket_id
                                        AND g.status='merged' AND g.merger_anomaly IS NULL
                                        AND g.head_sha=r.result_sha
                                        AND g.kind='per_run' AND g.run_id=r.id AND g.base_sha=r.base_sha
                                    )
                                    OR EXISTS (
                                        SELECT 1 FROM settled_job_runs s WHERE s.run_id=r.id
                                    )
                                )
                            )
                            OR (
                                (r.result_source='agent' OR (r.result_source='user' AND r.resolution='accept'))
                                AND EXISTS (
                                    SELECT 1 FROM ticket_lead_merges m
                                    WHERE m.ticket_id=r.ticket_id
                                      AND m.run_id=r.id
                                      AND m.result_sha=r.result_sha
                                )
                            )
                        ))
                    )
                )))",
            [ticket],
            |r| r.get(0),
        )?;
        if unresolved {
            return Err(Error::Refused(
                "this ticket still has unresolved runs or deliveries".into(),
            ));
        }

        // A local result branch is publication only; a local job merge records
        // the fast-forwarded SHA. Only a later merge of the same candidate and
        // target can retire a failed gate. Unknown lineage remains actionable.
        let unsettled: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pr_gates g WHERE g.ticket_id=?1 AND (
                g.auto_merge_armed=1 OR g.remote_intent IS NOT NULL
                OR g.merger_anomaly IS NOT NULL
                OR (g.status='merged' AND g.scm_policy='local_only' AND (
                    g.approved_at IS NULL OR g.pr_number IS NOT NULL
                    OR (g.kind='job_branch' AND g.merged_sha IS NOT g.head_sha)
                    OR (g.kind='per_run' AND (g.result_published_sha IS NOT g.head_sha
                        OR g.merged_sha IS NOT NULL))))
                OR (g.result_published_sha IS NOT NULL AND (
                    g.scm_policy IS NOT 'local_only' OR g.kind!='per_run' OR NOT EXISTS (
                        SELECT 1 FROM runs r WHERE r.id=g.run_id AND r.ticket_id=g.ticket_id
                        AND r.result_sha=g.result_published_sha AND r.base_sha=g.base_sha
                        AND r.review_only=0 AND r.result_source='agent'
                    )
                ))
                OR (g.status!='merged' AND NOT (
                    g.status IN ('failed','escalated','scope_violation') AND EXISTS (
                        SELECT 1 FROM pr_gates m WHERE m.ticket_id=g.ticket_id
                        AND m.run_id=g.run_id AND m.kind=g.kind AND m.repo_slug=g.repo_slug
                        AND m.branch=g.branch AND m.base_branch IS g.base_branch AND m.scm_policy IS g.scm_policy
                        AND m.base_sha=g.base_sha AND m.head_sha=g.head_sha
                        AND m.status='merged' AND m.rowid>g.rowid
                    )
                ))))",
            [ticket],
            |r| r.get(0),
        )?;
        if unsettled {
            return Err(Error::Refused(
                "this ticket still has unsettled gates".into(),
            ));
        }
        Ok(())
    }

    pub fn close_ticket(&self, ticket: &str, status: &str) -> Result<TicketIntent> {
        if !matches!(status, "done" | "cancelled") {
            return Err(Error::Invalid("status must be done or cancelled"));
        }
        let (ticket, status) = (ticket.to_owned(), status.to_owned());
        self.write(move |db| {
            let t = load_ticket(db, &ticket).map_err(|e| match e {
                Error::NotFound => Error::Missing("ticket not found".into()),
                other => other,
            })?;
            if matches!(t.status.as_str(), "done" | "cancelled") {
                return Err(Error::Refused(format!(
                    "this ticket is already {}",
                    t.status
                )));
            }
            Self::ensure_ticket_close(db, &ticket, &status)?;
            db.execute(
                "UPDATE tickets SET status=?2,blocked_reason=NULL,updated_at=?3 WHERE id=?1",
                params![ticket, status, now(db)?],
            )?;
            publish_ticket(db, &ticket)
        })
    }

    pub fn lead_merge_candidates(
        &self,
        ticket: &str,
    ) -> Result<(String, String, Vec<LeadMergeRunEvidence>)> {
        let (repo, status, runs) = self.lead_merge_candidates_with_base(ticket)?;
        Ok((repo, status, runs.into_iter().map(|c| c.run).collect()))
    }

    pub fn lead_merge_candidates_with_base(
        &self,
        ticket: &str,
    ) -> Result<(String, String, Vec<LeadMergeCandidate>)> {
        let ticket = ticket.to_owned();
        self.read(move |db| {
            let t = load_ticket(db, &ticket).map_err(|e| match e {
                Error::NotFound => Error::Missing("ticket not found".into()),
                other => other,
            })?;
            if t.status == "cancelled" {
                return Err(Error::Refused("this ticket is already cancelled".into()));
            }
            let runs = query_lead_merge_runs_with_base(db, &ticket)?;
            if runs.is_empty() {
                return Err(Error::Refused(
                    "this ticket has no delivered worker runs to settle".into(),
                ));
            }
            Ok((t.repo, t.status, runs))
        })
    }

    pub fn record_lead_merge_settlement(
        &self,
        ticket: &str,
        merged_sha: &str,
        merger: &str,
        expected_runs: &[LeadMergeRunEvidence],
    ) -> Result<LeadMergeSettlement> {
        for run in expected_runs {
            if !matches!(
                run.verified_by.as_str(),
                "ancestor" | "patch_equivalent" | "squash_equivalent"
            ) {
                return Err(Error::Invalid(
                    "verified_by must be ancestor, patch_equivalent, or squash_equivalent",
                ));
            }
        }
        let ticket = ticket.to_owned();
        let merged_sha = merged_sha.to_owned();
        let merger = merger.to_owned();
        let expected_runs = expected_runs.to_vec();
        self.write(move |db| {
            let t = load_ticket(db, &ticket).map_err(|e| match e {
                Error::NotFound => Error::Missing("ticket not found".into()),
                other => other,
            })?;
            if t.status == "cancelled" {
                return Err(Error::Refused("this ticket is already cancelled".into()));
            }
            let current_runs = query_lead_merge_runs(db, &ticket)?;
            if current_runs.len() != expected_runs.len()
                || current_runs
                    .iter()
                    .zip(&expected_runs)
                    .any(|(cur, exp)| cur.run_id != exp.run_id || cur.result_sha != exp.result_sha)
            {
                return Err(Error::Refused(
                    "ticket delivered runs changed during verification; retry".into(),
                ));
            }
            if current_runs.is_empty() {
                return Err(Error::Refused(
                    "this ticket has no delivered worker runs to settle".into(),
                ));
            }

            let existing = query_lead_merge_rows(db, &ticket)?;

            let mut existing_by_run = std::collections::HashMap::new();
            let mut existing_verified_at: Option<String> = None;
            for row in existing {
                if row.merged_sha != merged_sha || row.merger != merger {
                    return Err(Error::Refused(
                        "conflicting lead-merge settlement already recorded for this ticket".into(),
                    ));
                }
                if existing_verified_at.is_none() {
                    existing_verified_at = Some(row.verified_at);
                }
                existing_by_run.insert(row.run_id, (row.result_sha, row.verified_by));
            }

            let mut all_present = true;
            for run in &expected_runs {
                match existing_by_run.get(&run.run_id) {
                    Some((prev_result_sha, _)) if prev_result_sha != &run.result_sha => {
                        return Err(Error::Refused(format!(
                            "conflicting result_sha already recorded for run {}",
                            run.run_id
                        )));
                    }
                    Some((_, prev_verified_by)) if prev_verified_by != &run.verified_by => {
                        return Err(Error::Refused(format!(
                            "conflicting verified_by already recorded for run {}",
                            run.run_id
                        )));
                    }
                    Some(_) => {}
                    None => all_present = false,
                }
            }

            if t.status == "done" && !all_present {
                return Err(Error::Refused("this ticket is already done".into()));
            }

            let verified_at = if all_present {
                match existing_verified_at {
                    Some(ts) => ts,
                    None => now(db)?,
                }
            } else {
                let stamp = now(db)?;
                for run in &expected_runs {
                    db.execute(
                        "INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at, verified_by)
                         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
                         ON CONFLICT(ticket_id, run_id) DO NOTHING",
                        params![
                            ticket,
                            run.run_id,
                            run.result_sha,
                            merged_sha,
                            merger,
                            stamp,
                            run.verified_by
                        ],
                    )?;
                }
                stamp
            };

            Ok(LeadMergeSettlement {
                ticket_id: ticket,
                merged_sha,
                merger,
                verified_at,
                runs: expected_runs,
            })
        })
    }

    pub fn lead_merge_settlement(&self, ticket: &str) -> Result<Option<LeadMergeSettlement>> {
        let ticket = ticket.to_owned();
        self.read(move |db| {
            let rows = query_lead_merge_rows(db, &ticket)?;
            let Some(first) = rows.first() else {
                return Ok(None);
            };
            let (merged_sha, merger, verified_at) = (
                first.merged_sha.clone(),
                first.merger.clone(),
                first.verified_at.clone(),
            );
            let runs = rows
                .into_iter()
                .map(|row| LeadMergeRunEvidence {
                    run_id: row.run_id,
                    result_sha: row.result_sha,
                    verified_by: row.verified_by,
                })
                .collect();
            Ok(Some(LeadMergeSettlement {
                ticket_id: ticket,
                merged_sha,
                merger,
                verified_at,
                runs,
            }))
        })
    }
    pub fn extend_ticket_budget(&self, ticket: &str, add: u32) -> Result<TicketIntent> {
        if !(1..=crate::MAX_TICKET_RUNS).contains(&add) {
            return Err(Error::InvalidDetail(format!(
                "add_runs must be between 1 and {}",
                crate::MAX_TICKET_RUNS
            )));
        }
        let ticket = ticket.to_owned();
        self.write(move |db| {
            let t = load_ticket(db, &ticket)?;
            if matches!(t.status.as_str(), "done" | "cancelled") || t.limit + add > 100 {
                return Err(Error::ConflictError);
            }
            let (status, blocked_reason): (&str, Option<&str>) = if t.status == "blocked_on_user"
                && t.blocked_reason.as_deref() == Some("budget")
                && t.used < t.limit + add
            {
                ("active", None)
            } else {
                (&t.status, t.blocked_reason.as_deref())
            };
            db.execute(
                "UPDATE tickets SET max_runs=?2,status=?3,blocked_reason=?4,updated_at=?5 WHERE id=?1",
                params![ticket, t.limit + add, status, blocked_reason, now(db)?],
            )?;
            publish_ticket(db, &ticket)
        })
    }
    pub fn hub_ticket(
        &self,
        hub: &str,
        source: i64,
        title: &str,
        mandate: Value,
        max: u32,
    ) -> Result<TicketIntent> {
        self.hub_ticket_precise(hub, source, title, mandate, max)
            .map_err(|err| match err {
                Error::TicketMessageNotFound | Error::TicketMessageUsed => Error::ConflictError,
                other => other,
            })
    }
    pub fn hub_ticket_precise(
        &self,
        hub: &str,
        source: i64,
        title: &str,
        mandate: Value,
        max: u32,
    ) -> Result<TicketIntent> {
        self.hub_ticket_with_basis(hub, TicketBasis::Message(source), title, mandate, max)
    }
    pub fn hub_ticket_with_basis(
        &self,
        hub: &str,
        basis: TicketBasis,
        title: &str,
        mandate: Value,
        max: u32,
    ) -> Result<TicketIntent> {
        if !(1..=crate::MAX_TICKET_RUNS).contains(&max)
            || title.trim().is_empty()
            || title.len() > 256
            || mandate.to_string().len() > MAX_MANDATE_BYTES
        {
            return Err(Error::Invalid("invalid Ticket mandate"));
        }
        let (hub, title) = (hub.to_owned(), title.to_owned());
        self.write(move|db|{
            let repo:String=db.query_row("SELECT repo_cwd FROM sessions WHERE id=?1 AND role='hub'",
                [&hub],|r|r.get(0)).optional()?.ok_or(Error::TicketMessageNotFound)?;
            let source = resolve_basis(db, &hub, basis, &json!({"title":title,"mandate":mandate,"max_runs":max}))?;
            let existing:Option<(String,String,String,u32)>=db.query_row("SELECT id,title,mandate_json,max_runs FROM tickets WHERE basis_msg_id=?1",
                [source],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
            let data=mandate.to_string();
            if let Some((id,prior_title,prior_data,prior_budget))=existing{
                let same_mandate = prior_data==data || mandate_at_creation(&prior_data).is_ok_and(|m|m==mandate);
                if prior_title!=title || !same_mandate || prior_budget<max{return Err(Error::TicketMessageUsed);}
                return load_ticket(db,&id);
            }
            let id=crate::new_id('t');
            let stamp=now(db)?;
            db.execute("INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,basis_msg_id,max_runs,status,created_at,updated_at)
                VALUES(?1,?2,?3,?4,?5,'explicit_user',?6,?7,'active',?8,?8)",params![id,hub,repo,title,data,source,max,stamp])?;
            publish_ticket(db,&id)
        })
    }
    /// Add files to the `allowed_paths` of an active Ticket: all of them or
    /// none. `evaluate` applies the path policy, which lives above this crate.
    /// It sees the mandate of this transaction and returns only files that are
    /// not allowed yet, each as `(file, rule that allows exactly this file)`, or
    /// an error that refuses the whole request.
    pub fn hub_ticket_expand_scope<F>(
        &self,
        ticket: &str,
        paths: Vec<String>,
        reason: String,
        source: String,
        expected_epoch: Option<u64>,
        evaluate: F,
    ) -> Result<ExpandedTicket>
    where
        F: FnOnce(&Value, &[String]) -> Result<Vec<(String, String)>> + Send + 'static,
    {
        if !(1..=100).contains(&paths.len())
            || paths.iter().any(|p| p.trim().is_empty() || p.len() > 1024)
        {
            return Err(Error::Invalid(
                "paths must be 1 to 100 non-empty file paths of at most 1024 bytes",
            ));
        }
        if reason.trim().is_empty() || reason.len() > 1024 {
            return Err(Error::Invalid(
                "reason must be non-empty and at most 1024 bytes",
            ));
        }
        if source.trim().is_empty() || source.len() > 128 {
            return Err(Error::Invalid(
                "source must be non-empty and at most 128 bytes",
            ));
        }
        let id = ticket.to_owned();
        self.write(move |db| {
            let ticket = load_ticket(db, &id).map_err(|e| match e {
                Error::NotFound => Error::Missing("ticket not found".into()),
                other => other,
            })?;
            if ticket.status != "active" {
                return Err(Error::Refused(format!(
                    "ticket is not active (status: {})",
                    ticket.status
                )));
            }
            let paused: bool = db.query_row(
                "SELECT paused FROM host_pause_state WHERE singleton=1",
                [],
                |r| r.get(0),
            )?;
            if paused {
                return Err(Error::Refused("Host is globally paused".into()));
            }
            if let Some(expected) = expected_epoch {
                let current = crate::control_mode::read_state(db, &ticket.repo)?.control_epoch;
                if u64::try_from(current) != Ok(expected) {
                    return Err(Error::Refused(format!(
                        "control epoch changed (current: {current}, expected: {expected})"
                    )));
                }
            }
            let stored: String =
                db.query_row("SELECT mandate_json FROM tickets WHERE id=?1", [&id], |r| {
                    r.get(0)
                })?;
            let unreadable = || Error::Refused("ticket mandate is unreadable".into());
            let mut mandate: Value = serde_json::from_str(&stored).map_err(|_| unreadable())?;
            let before_paths: Vec<String> = match mandate.get("allowed_paths") {
                None => Vec::new(),
                Some(paths) => serde_json::from_value(paths.clone()).map_err(|_| unreadable())?,
            };
            let mut after_paths = before_paths.clone();
            let mut added_paths = Vec::new();
            for (path, rule) in evaluate(&mandate, &paths)? {
                if !after_paths.contains(&rule) {
                    after_paths.push(rule);
                    added_paths.push(path);
                }
            }
            if added_paths.is_empty() {
                return Ok(ExpandedTicket {
                    ticket,
                    before_paths,
                    after_paths,
                    added_paths,
                });
            }
            let stamp = now(db)?;
            let fields = mandate.as_object_mut().ok_or_else(unreadable)?;
            let mut audit = match fields.remove(SCOPE_EXPANSIONS) {
                None => Vec::new(),
                Some(Value::Array(entries)) => entries,
                Some(_) => return Err(unreadable()),
            };
            fields.insert("allowed_paths".into(), json!(after_paths));
            // The limit of creation also holds for what goes into prompts.
            if mandate.to_string().len() > MAX_MANDATE_BYTES {
                return Err(Error::Refused(
                    "the expanded Ticket mandate would be too large".into(),
                ));
            }
            audit.push(json!({
                "before_paths": before_paths,
                "after_paths": after_paths,
                "added_paths": added_paths,
                "reason": reason,
                "source": source,
                "recorded_at": stamp,
            }));
            mandate[SCOPE_EXPANSIONS] = json!(audit);
            let data = mandate.to_string();
            if data.len() > MAX_SCOPE_AUDIT_BYTES {
                return Err(Error::Refused(
                    "this ticket has too many scope expansions; create a new ticket".into(),
                ));
            }
            db.execute(
                "UPDATE tickets SET mandate_json=?2,updated_at=?3 WHERE id=?1",
                params![id, data, stamp],
            )?;
            let mut event = serde_json::to_value(&ticket)?;
            event["scope_expansion"] = json!({
                "added_paths": added_paths,
                "reason": reason,
                "source": source,
                "recorded_at": stamp,
            });
            Store::append_change(db, ChangeTopic::Ticket, &id, &event)?;
            Ok(ExpandedTicket {
                ticket,
                before_paths,
                after_paths,
                added_paths,
            })
        })
    }
    pub fn hub_ticket_for_dispatch(
        &self,
        hub: &str,
        ticket: &str,
        repo: &str,
    ) -> Result<TicketIntent> {
        let (hub, ticket, repo) = (hub.to_owned(), ticket.to_owned(), repo.to_owned());
        let checked = self.write(move |db| {
            let t = load_ticket(db, &ticket)?;
            if t.hub != hub || t.status != "active" {
                return Ok(None);
            }
            if t.repo != repo {
                return Ok(None);
            }
            if t.used >= t.limit {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason='budget',updated_at=?2 WHERE id=?1",
                    params![ticket, now(db)?],
                )?;
                publish_ticket(db, &ticket)?;
                return Ok(None);
            }
            Ok(Some(t))
        })?;
        checked.ok_or(Error::ConflictError)
    }
    pub fn hub_close_ticket_budget(&self, ticket: &str) -> Result<()> {
        let ticket = ticket.to_owned();
        self.write(move |db| {
            let t = load_ticket(db, &ticket)?;
            if t.status == "active" && t.used >= t.limit {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason='budget',updated_at=?2 WHERE id=?1",
                    params![ticket, now(db)?],
                )?;
                publish_ticket(db, &ticket)?;
            }
            Ok(())
        })
    }
    /// The Hub session that owns a Run. Events about a Run go to its own Hub,
    /// whichever project registered it and whenever it was registered.
    pub fn run_hub_session(&self, run_id: &str) -> Result<Option<String>> {
        let run_id = run_id.to_owned();
        self.read(move |db| {
            Ok(db
                .query_row(
                    "SELECT hub_session_id FROM runs WHERE id=?1",
                    [run_id],
                    |r| r.get(0),
                )
                .optional()?)
        })
    }

    /// The part of a stored mandate that is work instruction. The scope rules
    /// and the audit trail are host data, not part of what a Worker is told.
    pub fn work_mandate(mut stored: Value) -> Value {
        if let Some(fields) = stored.as_object_mut() {
            for key in TICKET_SCOPE_KEYS {
                fields.remove(key);
            }
        }
        stored
    }
    /// The Ticket and its [`Store::work_mandate`]. `allowed_paths` includes every
    /// expansion so far.
    pub fn hub_ticket_mandate(&self, id: &str) -> Result<(TicketIntent, Value)> {
        self.read(|db| {
            let t = load_ticket(db, id)?;
            let mandate =
                db.query_row("SELECT mandate_json FROM tickets WHERE id=?1", [id], |r| {
                    r.get::<_, String>(0)
                })?;
            Ok((t, Store::work_mandate(serde_json::from_str(&mandate)?)))
        })
    }
    /// Consume only a first, canonical terminal Run receipt. External input never
    /// supplies the receipt body or gets to select a different Ticket.
    pub fn hub_worker_receipt(&self, run: &str) -> Result<Option<String>> {
        let run = run.to_owned();
        self.write(move|db|{
            let row:Option<(String,String,String,Option<String>,u32)>=db.query_row(
                "SELECT hub_session_id,ticket_id,status,result_sha,current_attempt FROM runs WHERE id=?1
                 AND status IN ('done','failed','needs_review','interrupted')",
                 [&run],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
            let Some((hub,ticket,status,sha,attempt))=row else{return Ok(None);};
            let receipt_key=format!("{status}:a{attempt}");
            let changed=db.execute("INSERT OR IGNORE INTO hub_consumed_receipts(run_id,status) VALUES(?1,?2)",params![run,receipt_key])?;
            if changed==0{return Ok(None);}
            let payload=json!({"kind":"worker_receipt","run_id":run,"ticket_id":ticket,"status":status,"sha":sha});
            db.execute("INSERT INTO messages(session_id,source,text,metadata_json,created_at,queued)
                VALUES(?1,'host','Host verified Worker status',?2,?3,1)",params![hub,payload.to_string(),now(db)?])?;
            publish(db,db.last_insert_rowid())?;
            Ok(Some(hub))
        })
    }
    pub fn hub_inference_policy(&self, repo: &str) -> Result<(String, Vec<String>, Vec<String>)> {
        self.read(|db|{
            let saved:Option<(String,String,String)>=db.query_row(
                "SELECT inferred_mode,bot_actors_json,human_actors_json FROM admission_policies WHERE repo_cwd=?1",
                [repo],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            let Some((mode,bots,humans))=saved else{return Ok(("observe".into(),vec![],vec![]));};
            Ok((mode,serde_json::from_str(&bots)?,serde_json::from_str(&humans)?))
        })
    }

    pub fn hub_scope(&self, session: &str) -> Result<(String, String, String)> {
        self.read(|db|db.query_row("SELECT s.role,s.repo_cwd,p.kind FROM sessions s JOIN provider_profiles p ON s.profile_id=p.id
            WHERE s.id=?1 AND s.role IN ('hub','manager')",[session],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
            .optional()?.ok_or(Error::NotFound))
    }
    pub fn hub_idle_sessions(&self) -> Result<Vec<String>> {
        self.read(|db|{
            let mut q=db.prepare("SELECT DISTINCT m.session_id FROM messages m
                 JOIN sessions s ON s.id=m.session_id WHERE m.queued=1 AND m.turn_id IS NULL AND s.role IN ('hub','manager')")?;
            let v=q.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(v)
        })
    }
    pub fn hub_withdraw_message(&self, session: &str, message: i64) -> Result<String> {
        let session = session.to_owned();
        self.write(move |db| {
            let row: Option<(String, String, i64, Option<i64>)> = db
                .query_row(
                    "SELECT text, source, queued, turn_id FROM messages WHERE session_id=?1 AND id=?2",
                    params![session, message],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let Some((text, source, queued, turn_id)) = row else {
                return Err(Error::NotFound);
            };
            if source != "user" {
                return Err(Error::Invalid(
                    "only your own queued messages can be withdrawn",
                ));
            }
            if queued != 1 || turn_id.is_some() {
                return Err(Error::Invalid("message already started"));
            }
            db.execute(
                "DELETE FROM hub_input_requests WHERE message_id=?1",
                [message],
            )?;
            let deleted = db.execute(
                "DELETE FROM messages WHERE session_id=?1 AND id=?2 AND source='user' AND queued=1 AND turn_id IS NULL",
                params![session, message],
            )?;
            if deleted != 1 {
                return Err(Error::Invalid("message already started"));
            }
            Store::append_change(
                db,
                ChangeTopic::Message,
                &message.to_string(),
                &json!({"withdrawn": true}),
            )?;
            Ok(text)
        })
    }
    pub fn hub_tool_scope(
        &self,
        credential: &str,
        instance: &str,
    ) -> Result<Option<(i64, String, String, String)>> {
        self.read(|db|Ok(db.query_row("SELECT t.id,s.id,s.role,s.repo_cwd FROM turns t JOIN sessions s ON t.session_id=s.id
            WHERE t.host_instance_id=?1 AND t.mcp_token=?2 AND t.status='running' AND t.phase='authorized'
            AND t.mcp_revoked=0 AND t.run_id IS NULL AND t.mode=s.role AND s.role IN ('hub','manager')",
            params![instance,credential],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?))
    }
}
fn load_ticket(db: &Connection, id: &str) -> Result<TicketIntent> {
    db.query_row(
        "SELECT id,hub_session_id,repo_cwd,runs_used,max_runs,status,blocked_reason FROM tickets WHERE id=?1",
        [id],
        |r| {
            Ok(TicketIntent {
                id: r.get(0)?,
                hub: r.get(1)?,
                repo: r.get(2)?,
                used: r.get(3)?,
                limit: r.get(4)?,
                status: r.get(5)?,
                blocked_reason: r.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NotFound)
}
struct LeadMergeRow {
    run_id: String,
    result_sha: String,
    merged_sha: String,
    merger: String,
    verified_at: String,
    verified_by: String,
}

fn query_lead_merge_rows(db: &Connection, ticket: &str) -> Result<Vec<LeadMergeRow>> {
    let mut stmt = db.prepare(
        "SELECT run_id, result_sha, merged_sha, merger, verified_at, verified_by
         FROM ticket_lead_merges
         WHERE ticket_id=?1
         ORDER BY run_id ASC",
    )?;
    let rows = stmt
        .query_map([ticket], |r| {
            Ok(LeadMergeRow {
                run_id: r.get(0)?,
                result_sha: r.get(1)?,
                merged_sha: r.get(2)?,
                merger: r.get(3)?,
                verified_at: r.get(4)?,
                verified_by: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn query_lead_merge_runs_with_base(
    db: &Connection,
    ticket: &str,
) -> Result<Vec<LeadMergeCandidate>> {
    let mut stmt = db.prepare(
        "SELECT id, result_sha, base_sha FROM runs
         WHERE ticket_id=?1
           AND status='done'
           AND review_only=0
           AND result_sha IS NOT NULL
           AND (result_source='agent' OR (result_source='user' AND resolution='accept'))
         ORDER BY created_at ASC, id ASC",
    )?;
    let runs = stmt
        .query_map([ticket], |r| {
            Ok(LeadMergeCandidate {
                run: LeadMergeRunEvidence {
                    run_id: r.get(0)?,
                    result_sha: r.get(1)?,
                    verified_by: default_lead_merge_verified_by(),
                },
                base_sha: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(runs)
}
fn query_lead_merge_runs(db: &Connection, ticket: &str) -> Result<Vec<LeadMergeRunEvidence>> {
    Ok(query_lead_merge_runs_with_base(db, ticket)?
        .into_iter()
        .map(|c| c.run)
        .collect())
}
pub(crate) fn publish_ticket(db: &Connection, id: &str) -> Result<TicketIntent> {
    let t = load_ticket(db, id)?;
    Store::append_change(db, ChangeTopic::Ticket, id, &serde_json::to_value(&t)?)?;
    Ok(t)
}

impl Store {
    pub fn builtin_profiles(&self) -> Result<()> {
        self.write(|db|{
            for (id,label,kind,base,account,models) in [
                ("builtin-hub","Codex CLI","codex_cli",None,None,"[\"default\"]"),
                ("claude-cli","Claude CLI","claude_cli",None,None,"[\"default\",\"claude-opus-5-5\"]"),
                ("agy-cli","Antigravity CLI","agy_cli",None,None,"[\"default\"]"),
                ("dsh-cli","DeepSeek Harness CLI","dsh_cli",None,None,"[\"default\"]"),
                ("builtin-mcode","MiniMax Code CLI","mcode_cli",None,None,"[\"default\",\"MiniMax-M4\"]"),
                ("deepseek-api","DeepSeek API","openai_compat",Some("https://api.deepseek.com"),Some("deepseek"),"[\"deepseek-flash\",\"deepseek-v4-pro\"]"),
            ] {
                db.execute("INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                    VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,label,kind,base,account,models,now(db)?])?;
            }
            db.execute("UPDATE provider_profiles SET models_json=?1 WHERE id='claude-cli' AND kind='claude_cli' AND base_url IS NULL AND keyring_account IS NULL AND models_json=?2",
                ["[\"default\",\"claude-opus-5-5\"]", "[\"default\"]"])?;
            // A Worker Run creates `builtin-<vendor>` with no models; the mcode Hub
            // shares that id, so give an empty row the Hub's model list.
            db.execute("UPDATE provider_profiles SET models_json=?1, display_name='MiniMax Code CLI' WHERE id='builtin-mcode' AND kind='mcode_cli' AND models_json='[]'",
                ["[\"default\",\"MiniMax-M4\"]"])?;
            let upgraded=db.execute("UPDATE provider_profiles SET models_json=?1
                WHERE id='deepseek-api' AND kind='openai_compat' AND base_url='https://api.deepseek.com'
                AND keyring_account='deepseek' AND models_json=?2",
                ["[\"deepseek-flash\",\"deepseek-v4-pro\"]","[\"deepseek-v4.1\"]"])?;
            if upgraded==1 {
                db.execute("UPDATE sessions SET provider_model='deepseek-flash'
                    WHERE profile_id='deepseek-api' AND provider_model='deepseek-v4.1'",[])?;
            }
            Ok(())
        })
    }
    pub fn hub_profiles(&self) -> Result<Vec<Value>> {
        self.read(|db|{
            let mut q=db.prepare("SELECT id,display_name,kind,models_json FROM provider_profiles ORDER BY id")?;
            let rows=q.query_map([],|r|{
                let models:Vec<String>=crate::parse_json(r.get(3)?,3)?;
                Ok(json!({"id":r.get::<_,String>(0)?,"display_name":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,"models":models}))
            })?.collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }
    pub fn hub_switch_profile(&self, session: &str, profile: &str, model: &str) -> Result<()> {
        self.hub_switch_profile_with_models(session, profile, model, None)
    }
    pub fn hub_switch_profile_with_models(
        &self,
        session: &str,
        profile: &str,
        model: &str,
        effective: Option<Vec<String>>,
    ) -> Result<()> {
        let (session, profile, model) = (session.to_owned(), profile.to_owned(), model.to_owned());
        self.write(move|db|{
            let models:String=db.query_row("SELECT models_json FROM provider_profiles WHERE id=?1",[&profile],|r|r.get(0))
                .optional()?.ok_or_else(|| Error::Missing("profile not found".into()))?;
            let offered = match effective { Some(models) => models, None => serde_json::from_str::<Vec<String>>(&models)? };
            if !offered.contains(&model){return Err(Error::Refused(format!("model {model} is not offered by profile {profile}; choose one of: {}", offered.join(", "))));}
            let running=db.query_row("SELECT EXISTS(SELECT 1 FROM turns WHERE session_id=?1 AND status='running')",
                [&session],|r|r.get::<_,bool>(0))?;
            if running {return Err(Error::Refused("stop the Hub turn before switching profile".into()));}
            if db.execute("UPDATE sessions SET profile_id=?2,provider_model=?3 WHERE id=?1 AND role IN ('hub','manager')",
                params![session,profile,model])?!=1{return Err(Error::NotFound);}
            Ok(())
        })
    }
}

impl Store {
    pub fn hub_tickets(&self) -> Result<Vec<TicketIntent>> {
        self.read(|db| {
            let mut q = db.prepare("SELECT id FROM tickets ORDER BY created_at,id")?;
            let ids = q
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            ids.iter().map(|id| load_ticket(db, id)).collect()
        })
    }
}
impl Store {
    pub fn hub_local_usage(&self) -> Result<Vec<Value>> {
        self.read(|db|{
            let mut q=db.prepare("SELECT CASE WHEN provider_label LIKE '%deepseek%' OR provider_label LIKE '%dsh%' THEN 'DeepSeek'
                    WHEN provider_label LIKE '%claude%' THEN 'Claude'
                    WHEN provider_label LIKE '%agy%' THEN 'Antigravity' ELSE 'Codex' END AS vendor,
                sum(json_extract(metadata_json,'$.usage.total_tokens')),
                sum(json_extract(metadata_json,'$.usage.cost')),
                max(json_extract(metadata_json,'$.usage.prompt_tokens')),
                count(*)
                FROM messages WHERE metadata_json IS NOT NULL AND json_type(metadata_json,'$.usage')='object'
                    AND created_at >= strftime('%Y-%m-%dT%H:%M:%fZ','now','-1 day')
                GROUP BY vendor")?;
            let rows=q.query_map([],|r|Ok(json!({"vendor":r.get::<_,String>(0)?,
                "tokens":r.get::<_,Option<i64>>(1)?,"cost":r.get::<_,Option<f64>>(2)?,"context":r.get::<_,Option<i64>>(3)?,
                "turns":r.get::<_,i64>(4)? })))?.collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }
}

#[cfg(test)]
mod provider_inventory_tests {
    use super::*;
    #[test]
    fn claude_stock_profile_upgrades_without_overwriting_custom_models() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path().join("claude.db")).unwrap();
        store.builtin_profiles().unwrap();
        let models = || {
            store
                .hub_profiles()
                .unwrap()
                .into_iter()
                .find(|p| p["id"] == "claude-cli")
                .unwrap()["models"]
                .clone()
        };
        assert_eq!(models(), json!(["default", "claude-opus-5-5"]));
        store.write(|db| { db.execute("UPDATE provider_profiles SET models_json='[\"default\"]' WHERE id='claude-cli'", [])?; Ok(()) }).unwrap();
        store.builtin_profiles().unwrap();
        assert_eq!(models(), json!(["default", "claude-opus-5-5"]));
        store
            .write(|db| {
                db.execute(
                    "UPDATE provider_profiles SET models_json='[\"custom\"]' WHERE id='claude-cli'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        store.builtin_profiles().unwrap();
        assert_eq!(models(), json!(["custom"]));
    }
    #[test]
    fn stock_deepseek_prefers_flash_and_only_upgrades_the_unchanged_stock_profile() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path().join("inventory.db")).unwrap();
        store.builtin_profiles().unwrap();
        let lookup = || {
            store
                .hub_profiles()
                .unwrap()
                .into_iter()
                .find(|p| p["id"] == "deepseek-api")
                .unwrap()
        };
        assert_eq!(
            lookup()["models"],
            json!(["deepseek-flash", "deepseek-v4-pro"])
        );
        store.write(|db|{
            db.execute_batch("
                UPDATE provider_profiles SET models_json='[\"deepseek-v4.1\"]' WHERE id='deepseek-api';
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                    VALUES('fixture','Fixture','hub','project','deepseek-api','deepseek-v4.1','now');
                INSERT INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                    VALUES('custom','Custom','openai_compat','https://custom.example.invalid','fixture','[\"deepseek-v4.1\"]','now');
            ")?;
            Ok(())
        }).unwrap();
        store.builtin_profiles().unwrap();
        store.builtin_profiles().unwrap();
        assert_eq!(
            lookup()["models"],
            json!(["deepseek-flash", "deepseek-v4-pro"])
        );
        store
            .read(|db| {
                let chosen: String = db.query_row(
                    "SELECT provider_model FROM sessions WHERE id='fixture'",
                    [],
                    |r| r.get(0),
                )?;
                let custom: String = db.query_row(
                    "SELECT models_json FROM provider_profiles WHERE id='custom'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(chosen, "deepseek-flash");
                assert_eq!(
                    serde_json::from_str::<Value>(&custom).unwrap(),
                    json!(["deepseek-v4.1"])
                );
                Ok(())
            })
            .unwrap();
        store.write(|db|{
            db.execute("UPDATE provider_profiles SET base_url='https://custom.example.invalid',models_json='[\"deepseek-v4.1\"]'
                WHERE id='deepseek-api'",[])?;
            Ok(())
        }).unwrap();
        store.builtin_profiles().unwrap();
        assert_eq!(lookup()["models"], json!(["deepseek-v4.1"]));
    }

    #[test]
    fn builtin_profiles_includes_agy_cli_and_manager_sets_agy_vendor() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path().join("agy_profile.db")).unwrap();
        store.builtin_profiles().unwrap();
        let agy = store
            .hub_profiles()
            .unwrap()
            .into_iter()
            .find(|p| p["id"] == "agy-cli")
            .unwrap();
        assert_eq!(agy["kind"], "agy_cli");
        assert_eq!(agy["models"], json!(["default"]));

        store
            .write(|db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub-1','Hub','hub','/repo','agy-cli','default','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let mgr_id = store
            .register_manager("hub-1", "agy-cli", "default", "Agy Advisor")
            .unwrap();
        let vendor: Option<String> = store
            .read(|db| {
                Ok(
                    db.query_row("SELECT vendor FROM sessions WHERE id=?1", [&mgr_id], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(vendor.as_deref(), Some("agy"));
    }
}

#[cfg(test)]
mod input_replay_tests {
    use super::*;

    #[test]
    fn replay_requires_original_source_sender_and_text() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path().join("hub.db")).unwrap();
        let (hub, _) = store.project_hub("/repo", "Hub").unwrap();
        let reviewer = || Some(json!({"sender": "reviewer"}));
        let first = store.hub_enqueue(&hub, "user", "same").unwrap();
        let review = store
            .hub_enqueue_with_metadata(&hub, "review", "same", reviewer())
            .unwrap();
        let observation = store.hub_enqueue_external(&hub, "host", "same").unwrap();

        for conflict in [
            store.hub_enqueue(&hub, "user", "different"),
            store.hub_enqueue_with_metadata(&hub, "user", "same", reviewer()),
            store.hub_enqueue(&hub, "review", "same"),
            store.hub_enqueue_external(&hub, "user", "same"),
            store.hub_enqueue(&hub, "host", "same"),
            // Even identical metadata must not erase the trusted source.
            store.hub_enqueue_with_metadata(&hub, "host", "same", observation.metadata.clone()),
        ] {
            assert!(matches!(conflict, Err(Error::ConflictError)));
        }
        let claim = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
        assert_eq!(claim.inputs.len(), 3);
        assert_eq!(claim.inputs[0].id, first.id);
        assert_eq!(claim.inputs[1].id, review.id);
        assert_eq!(claim.inputs[2].id, observation.id);
        assert_eq!(
            store
                .hub_enqueue_with_metadata(&hub, "review", "same", reviewer())
                .unwrap(),
            claim.inputs[1]
        );
        assert_eq!(
            store.hub_enqueue_external(&hub, "host", "same").unwrap(),
            claim.inputs[2]
        );
        assert_eq!(store.hub_messages(&hub).unwrap(), claim.inputs);
    }

    #[test]
    fn replay_preserves_basis_and_delivery_across_claim_recovery_and_reopen() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("hub.db");
        let store = Store::open(&path).unwrap();
        let (hub, _) = store.project_hub("/repo", "Hub").unwrap();
        let basis = store.hub_record_basis(&hub, "basis", "same").unwrap();
        assert!(matches!(
            store.hub_enqueue(&hub, "basis", "same"),
            Err(Error::ConflictError)
        ));
        assert!(store.hub_claim(&hub, "host", "boot").unwrap().is_none());

        let original = store.hub_enqueue(&hub, "send", "same").unwrap();
        assert!(matches!(
            store.hub_record_basis(&hub, "send", "same"),
            Err(Error::ConflictError)
        ));
        let turn = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
        assert_eq!(store.hub_enqueue(&hub, "send", "same").unwrap(), turn.input);
        assert!(matches!(
            store.hub_record_basis(&hub, "send", "same"),
            Err(Error::ConflictError)
        ));
        store
            .hub_end_without_reply(turn.id, "never_started")
            .unwrap();
        assert_eq!(store.hub_enqueue(&hub, "send", "same").unwrap(), original);
        let retry = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
        assert_eq!(retry.inputs.len(), 1);
        let delivered = retry.input.clone();
        assert_eq!(delivered.id, original.id);
        store.hub_authorize(retry.id, None).unwrap();
        store.hub_finish(retry, HubCompletion::default()).unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        let history = store.hub_messages(&hub).unwrap();
        assert_eq!(
            store.hub_record_basis(&hub, "basis", "same").unwrap(),
            basis
        );
        assert_eq!(store.hub_enqueue(&hub, "send", "same").unwrap(), delivered);
        assert!(matches!(
            store.hub_record_basis(&hub, "send", "same"),
            Err(Error::ConflictError)
        ));
        assert!(store.hub_claim(&hub, "host", "boot").unwrap().is_none());
        assert_eq!(store.hub_messages(&hub).unwrap(), history);
    }
}

#[cfg(test)]
mod turn_end_tests {
    use super::*;

    #[test]
    fn never_started_requeues_inputs_but_keeps_hub_error_attached_to_turn() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path().join("never_started.db")).unwrap();
        store.builtin_profiles().unwrap();
        let (hub, _) = store.project_hub("/repo", "Hub").unwrap();
        let input = store.hub_enqueue(&hub, "req-1", "hello").unwrap();
        let turn = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
        let err_id: i64 = store
            .write({
                let hub = hub.clone();
                let turn_id = turn.id;
                move |db| {
                    db.execute(
                        "INSERT INTO messages(session_id,turn_id,source,text,metadata_json,created_at)
                         VALUES(?1,?2,'host','Hub turn failed: test.','{\"kind\":\"hub_error\"}',?3)",
                        params![hub, turn_id, now(db)?],
                    )?;
                    Ok(db.last_insert_rowid())
                }
            })
            .unwrap();
        store
            .hub_end_without_reply(turn.id, "never_started")
            .unwrap();
        let msgs = store.hub_messages(&hub).unwrap();
        let user_msg = msgs.iter().find(|m| m.id == input.id).unwrap();
        assert!(user_msg.queued);
        assert_eq!(user_msg.turn_id, None);
        let err_msg = msgs.iter().find(|m| m.id == err_id).unwrap();
        assert!(!err_msg.queued);
        assert_eq!(err_msg.turn_id, Some(turn.id));
    }

    #[test]
    fn never_started_with_malformed_metadata_fails_without_partial_requeue() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path().join("malformed_metadata.db")).unwrap();
        store.builtin_profiles().unwrap();
        let (hub, _) = store.project_hub("/repo", "Hub").unwrap();
        let input = store.hub_enqueue(&hub, "req-1", "hello").unwrap();
        let turn = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
        store
            .write({
                let id = input.id;
                move |db| {
                    db.execute(
                        "UPDATE messages SET metadata_json='{not-json' WHERE id=?1",
                        [id],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        let err = store
            .hub_end_without_reply(turn.id, "never_started")
            .unwrap_err();
        assert!(
            err.to_string().contains("not-json") || !err.to_string().is_empty(),
            "unexpected error: {err:?}"
        );
        let (turn_id, queued): (Option<i64>, i64) = store
            .read({
                let id = input.id;
                move |db| {
                    Ok(db.query_row(
                        "SELECT turn_id, queued FROM messages WHERE id=?1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?)
                }
            })
            .unwrap();
        assert_eq!(turn_id, Some(turn.id));
        assert_eq!(queued, 0);
    }
}

#[cfg(test)]
mod ticket_authority_tests {
    use super::*;

    #[test]
    fn a_withdrawn_original_cannot_be_replaced_by_the_lead_summary() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store")).unwrap();
        let (hub, _) = store.project_hub("/repo", "Hub").unwrap();
        let original = store.hub_enqueue(&hub, "request", "Fix README").unwrap();
        let target = json!({"title":"Fix","mandate":{"goal":"Fix README"},"max_runs":1});
        let relay = store
            .hub_record_lead_action(&hub, "relay", "Summary", target.clone(), Some(original.id))
            .unwrap();
        assert!(store.hub_record_basis(&hub, "relay", "Summary").is_err());
        assert!(store
            .hub_record_basis(&hub, "request", "Fix README")
            .is_err());
        store.hub_withdraw_message(&hub, original.id).unwrap();
        let create = |id| store.hub_ticket(&hub, id, "Fix", target["mandate"].clone(), 1);
        assert!(create(relay.id).is_err());
        let historical = store
            .hub_enqueue_with_metadata(&hub, "lead-ticket-legacy", "Summary", None)
            .unwrap();
        assert!(create(historical.id).is_err());
        assert!(store.hub_tickets().unwrap().is_empty());
        // The request key can be reused after withdrawal, not the withdrawn identity.
        let fresh = store.hub_enqueue(&hub, "request", "Fix README").unwrap();
        assert_ne!(fresh.id, original.id);
        assert!(create(relay.id).is_err());
        let ticket = create(fresh.id).unwrap();
        assert_eq!(create(fresh.id).unwrap().id, ticket.id);
        assert_eq!(store.hub_tickets().unwrap().len(), 1);
    }

    #[test]
    fn references_are_idempotent_but_never_interchangeable_with_requests() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store")).unwrap();
        let (hub, _) = store.project_hub("/repo", "Hub").unwrap();
        let item = store.hub_record_reference(&hub, "ref", "Article").unwrap();
        assert_eq!(
            store.hub_record_reference(&hub, "ref", "Article").unwrap(),
            item
        );
        assert!(!item.queued);
        assert!(store.hub_record_reference(&hub, "ref", "Changed").is_err());
        assert!(store
            .hub_enqueue_with_metadata(&hub, "ref", "Article", None)
            .is_err());
        assert!(store.hub_record_basis(&hub, "ref", "Article").is_err());
        assert!(store
            .hub_ticket(&hub, item.id, "Do it", json!({}), 1)
            .is_err());
        assert!(store.hub_claim(&hub, "host", "boot").unwrap().is_none());
        let request = store
            .hub_enqueue_with_metadata(&hub, "ask", "Summarize this", None)
            .unwrap();
        assert!(store
            .hub_record_reference(&hub, "ask", "Summarize this")
            .is_err());
        let claim = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
        assert_eq!(claim.inputs.len(), 1);
        assert_eq!(claim.input.id, request.id);
        assert!(store
            .hub_delta(&claim, true)
            .unwrap()
            .messages
            .contains(&item));
    }
}
