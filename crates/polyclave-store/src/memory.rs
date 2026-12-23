use crate::attempts::{parse_review_report_verdict, report_states};
use crate::stage4::{cosine, decode_f32_le, local_embedding, memory_embedding_blob};
use crate::{decode_enum, enum_value, new_id, now, parse_json, Error, Result, Store};
use polyclave_proto::{ChangeTopic, MemoryItemDto, MemoryKind, MemoryScope, MemoryStatus, RunDto};
use rusqlite::{named_params, params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct CandidateMemory {
    pub kind: MemoryKind,
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Default)]
pub struct MemoryFilter<'a> {
    pub repo: Option<&'a str>,
    pub scope: Option<MemoryScope>,
    pub query: Option<&'a str>,
    pub kinds: &'a [MemoryKind],
    pub limit: Option<usize>,
}

const COLUMNS: &str = "m.id,m.scope,m.repo_cwd,m.kind,m.title,m.content,m.tags_json,m.evidence_json,m.status,m.supersedes_id,m.created_by,m.source_run_id,m.source_turn_id,m.created_at,m.updated_at";

// Old ledgers used the same host/verified/receipt shape for arbitrary
// resolution notes and real verdicts. Do not rewrite that history or infer
// authorship from prose. Only retrieve an untagged receipt backed by R1 for
// this very Run and SHA, even after retry clears the Run's resolution.
pub(crate) const VERIFIED_MEMORY: &str = "m.status='verified' AND (
    m.scope!='run' OR m.kind!='receipt' OR (
        m.created_by='host' AND (
            json_extract(m.evidence_json,'$.source')='host_fact' OR EXISTS (
                SELECT 1 FROM runs r JOIN results x
                  ON x.run_id=r.id AND x.attempt_id=r.accepted_attempt_id AND x.accepted=1
                WHERE r.id=m.source_run_id AND r.repo_cwd=m.repo_cwd AND r.status='done'
                  AND r.result_source='agent' AND r.detail IS NULL AND r.resolution IS NULL
                  AND r.result_sha!='' AND r.result_sha=json_extract(x.payload_json,'$.sha')
                  AND r.id=json_extract(m.evidence_json,'$.run_id')
                  AND r.result_sha=json_extract(m.evidence_json,'$.sha')
            )
        )
    )
)";

fn validate_memory_text(title: &str, content: &str, tags: &[String]) -> Result<()> {
    if title.trim().is_empty()
        || content.trim().is_empty()
        || content.len() > 16_384
        || title.len() > 256
        || tags.len() > 32
        || tags.iter().any(|t| t.len() > 64)
    {
        return Err(Error::Invalid("invalid memory content"));
    }
    Ok(())
}

fn read_memory(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryItemDto> {
    Ok(MemoryItemDto {
        id: row.get(0)?,
        scope: decode_enum(&row.get::<_, String>(1)?)?,
        repo_cwd: row.get(2)?,
        kind: decode_enum(&row.get::<_, String>(3)?)?,
        title: row.get(4)?,
        content: row.get(5)?,
        tags: parse_json(row.get(6)?, 6)?,
        evidence: row
            .get::<_, Option<String>>(7)?
            .map(|s| parse_json(s, 7))
            .transpose()?,
        status: decode_enum(&row.get::<_, String>(8)?)?,
        supersedes_id: row.get(9)?,
        created_by: row.get(10)?,
        source_run_id: row.get(11)?,
        source_turn_id: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

impl Store {
    /// Provenance is derived from the authenticated turn, not the tool arguments.
    pub fn propose_memory(&self, turn_id: i64, input: CandidateMemory) -> Result<MemoryItemDto> {
        validate_memory_text(&input.title, &input.content, &input.tags)?;
        self.write(move |db| {
            use rusqlite::OptionalExtension;
            let source: Option<(String,String,String)> = db.query_row(
               "SELECT r.repo_cwd,r.id,r.vendor FROM turns t JOIN runs r ON r.id=t.run_id
                WHERE t.id=?1 AND t.status='running' AND t.phase='authorized' AND t.mcp_revoked=0 AND t.attempt_id=
                (SELECT id FROM attempts WHERE run_id=r.id AND attempt_no=r.current_attempt)",
               [turn_id], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            let Some((repo,run,author))=source else {return Err(Error::ConflictError)};
            let id = new_id('m');
            let blob = memory_embedding_blob(&input.title, &input.content, &input.tags);
            db.execute("INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,status,created_by,
                 source_run_id,source_turn_id,embedding_blob,created_at,updated_at) VALUES(?1,'project',?2,?3,?4,?5,?6,'candidate',?7,?8,?9,?10,?11,?11)",
                 params![id,repo,enum_value(input.kind)?,input.title,input.content,serde_json::to_string(&input.tags)?,author,run,turn_id,blob,now(db)?])?;
            let record = db.query_row(&format!("SELECT {COLUMNS} FROM memory_items m WHERE m.id=?1"),[&id],read_memory)?;
            Store::append_change(db,ChangeTopic::Memory,&id,&serde_json::to_value(&record)?)?;
            Ok(record)
        })
    }

    /// Host-only fact writer. Must be called from the transaction that commits the verdict.
    pub fn record_run_memory(
        db: &Connection,
        run: &str,
        repo: &str,
        title: &str,
        sha: Option<&str>,
    ) -> Result<()> {
        let id = new_id('m');
        let blob = memory_embedding_blob(title, title, &[]);
        db.execute("INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,evidence_json,status,created_by,
           source_run_id,embedding_blob,created_at,updated_at) VALUES(?1,'run',?2,'receipt',?3,?3,?4,'verified','host',?5,?6,?7,?7)",
           params![id,repo,title,json!({"source":"host_fact","run_id":run,"sha":sha}).to_string(),run,blob,now(db)?])?;
        let record = db.query_row(
            &format!("SELECT {COLUMNS} FROM memory_items m WHERE m.id=?1"),
            [&id],
            read_memory,
        )?;
        Store::append_change(db, ChangeTopic::Memory, &id, &serde_json::to_value(record)?)?;
        Ok(())
    }

    /// Keep the authenticated actor's note verbatim as history, never a
    /// promotable candidate or technical receipt. The Run itself records the
    /// disposition; archive both in the same transaction before any pullback.
    pub fn record_run_resolution(
        db: &Connection,
        prior: &RunDto,
        resolved: &RunDto,
        attempt_id: Option<i64>,
        actor: &str,
        note: &str,
    ) -> Result<()> {
        let id = new_id('m');
        let resolution = resolved.resolution.as_deref().ok_or(Error::ConflictError)?;
        let evidence = json!({
            "source": "manual_resolution",
            "run_id": prior.id,
            "attempt_id": attempt_id,
            "attempt_no": prior.current_attempt,
            "prior_status": prior.status,
            "prior_detail": prior.detail,
            "observed_sha": prior.observed_sha,
            "resolution": resolution,
            "seen_sha": resolved.result_sha.as_ref().filter(|_| resolution == "accept"),
        });
        db.execute(
            "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,evidence_json,status,
                 created_by,source_run_id,created_at,updated_at)
             VALUES(?1,'run',?2,'decision',?3,?4,?5,'archived',?6,?7,?8,?8)",
            params![
                id,
                prior.repo_cwd,
                format!("Manual run resolution: {resolution}"),
                note,
                evidence.to_string(),
                actor,
                prior.id,
                resolved.updated_at
            ],
        )?;
        publish_memory(db, &id)?;
        Ok(())
    }

    pub fn verified_memory_count(db: &Connection) -> Result<i64> {
        Ok(db.query_row(
            &format!("SELECT COUNT(*) FROM memory_items m WHERE {VERIFIED_MEMORY}"),
            [],
            |r| r.get(0),
        )?)
    }

    pub fn find_memory(&self, filter: MemoryFilter<'_>) -> Result<Vec<MemoryItemDto>> {
        let clean = filter
            .query
            .map(|q| q.replace('\0', " "))
            .unwrap_or_default();
        let raw_query = clean.trim().to_owned();
        if raw_query.len() > 2048 {
            return Err(Error::Invalid("memory query too long"));
        }
        let query = (!raw_query.is_empty())
            .then(|| {
                raw_query
                    .split_whitespace()
                    .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|q| !q.is_empty());
        let kinds = serde_json::to_string(filter.kinds)?;
        let scope = filter.scope.map(enum_value).transpose()?;
        let limit = filter.limit.unwrap_or(20).clamp(1, 100) as u32;
        self.read(|db|{
            let Some(fts_query) = query.as_deref() else {
                let mut stmt=db.prepare(&format!("SELECT {COLUMNS} FROM memory_items m
                      WHERE {VERIFIED_MEMORY} AND (:scope IS NULL OR m.scope=:scope)
                      AND (:repo IS NULL OR m.repo_cwd=:repo OR m.scope='global')
                      AND (:kinds='[]' OR m.kind IN (SELECT value FROM json_each(:kinds)))
                      ORDER BY m.updated_at DESC,m.id LIMIT :limit"))?;
                let result=stmt.query_map(named_params!{":scope":scope,":repo":filter.repo,":kinds":kinds,":limit":limit},read_memory)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                return Ok(result);
            };

            let fetch_limit = (limit * 2).min(200);
            let mut stmt=db.prepare(&format!("SELECT {COLUMNS} FROM memory_items m JOIN memory_items_fts ON memory_items_fts.rowid=m.rowid
                  WHERE {VERIFIED_MEMORY} AND (:scope IS NULL OR m.scope=:scope)
                  AND (:repo IS NULL OR m.repo_cwd=:repo OR m.scope='global')
                  AND (:kinds='[]' OR m.kind IN (SELECT value FROM json_each(:kinds))) AND memory_items_fts MATCH :query
                  ORDER BY m.updated_at DESC,m.id LIMIT :limit"))?;
            let fts_results=stmt.query_map(named_params!{":scope":scope,":repo":filter.repo,":kinds":kinds,":query":fts_query,":limit":fetch_limit},read_memory)?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let q_vec = local_embedding(&raw_query);
            let mut sem_stmt = db.prepare(&format!("SELECT {COLUMNS}, m.embedding_blob FROM memory_items m
                  WHERE {VERIFIED_MEMORY} AND m.embedding_blob IS NOT NULL
                  AND (:scope IS NULL OR m.scope=:scope)
                  AND (:repo IS NULL OR m.repo_cwd=:repo OR m.scope='global')
                  AND (:kinds='[]' OR m.kind IN (SELECT value FROM json_each(:kinds)))"))?;
            let mut sem_scored: Vec<(MemoryItemDto, f32)> = sem_stmt
                .query_map(named_params!{":scope":scope,":repo":filter.repo,":kinds":kinds}, |r| {
                    let dto = read_memory(r)?;
                    let blob: Vec<u8> = r.get(15)?;
                    Ok((dto, blob))
                })?
                .filter_map(|res| {
                    let (dto, blob) = res.ok()?;
                    let score = cosine(&q_vec, &decode_f32_le(&blob));
                    (score >= 0.45).then_some((dto, score))
                })
                .collect();
            sem_scored.sort_by(|a, b| b.1.total_cmp(&a.1));
            sem_scored.truncate(fetch_limit as usize);

            let mut fused: HashMap<String, (MemoryItemDto, f32)> = HashMap::new();
            for (rank, item) in fts_results.into_iter().enumerate() {
                let s = 1.0 / (60.0 + rank as f32);
                fused.entry(item.id.clone()).and_modify(|e| e.1 += s).or_insert((item, s));
            }
            for (rank, (item, _)) in sem_scored.into_iter().enumerate() {
                let s = 0.75 / (60.0 + rank as f32);
                fused.entry(item.id.clone()).and_modify(|e| e.1 += s).or_insert((item, s));
            }
            let mut merged: Vec<(MemoryItemDto, f32)> = fused.into_values().collect();
            merged.sort_by(|a, b| {
                b.1.total_cmp(&a.1)
                    .then_with(|| b.0.updated_at.cmp(&a.0.updated_at))
                    .then_with(|| a.0.id.cmp(&b.0.id))
            });
            merged.truncate(limit as usize);
            Ok(merged.into_iter().map(|(dto, _)| dto).collect())
        })
    }
}

/// Trusted actor identity is assigned by the host, never deserialized from a tool.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Curator {
    User,
    Hub,
}
#[derive(Clone)]
pub enum MemoryAction {
    Commit,
    Supersede(String),
    Archive,
}

// Provenance also protects older user corrections and host facts without an explicit flag.
// Only an approval that names the lowering can switch that provenance rule off.
fn requires_user_confirmation(item: &MemoryItemDto) -> bool {
    if evidence_flag(item, "requires_user_confirmation") {
        return true;
    }
    matches!(item.created_by.as_str(), "user" | "host") && !evidence_flag(item, PROTECTION_LOWERED)
}

const PROTECTION_LOWERED: &str = "protection_lowered";
/// Ids of protected records whose topic an explicit user approval released.
const PROTECTION_RELEASED: &str = "protection_released";

fn evidence_field<'a>(item: &'a MemoryItemDto, name: &str) -> Option<&'a Value> {
    item.evidence.as_ref().and_then(|e| e.get(name))
}

fn evidence_flag(item: &MemoryItemDto, name: &str) -> bool {
    evidence_field(item, name).and_then(Value::as_bool) == Some(true)
}

fn evidence_text<'a>(item: &'a MemoryItemDto, name: &str) -> Option<&'a str> {
    evidence_field(item, name).and_then(Value::as_str)
}

/// Case and punctuation do not make a new topic.
fn normalize_key(raw: &str) -> String {
    let key = raw
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    if key.is_empty() {
        raw.trim().to_owned()
    } else {
        key
    }
}

/// Whitespace only: numbers, case and negation are part of a conclusion.
fn normalize_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn same_topic(a: &MemoryItemDto, b: &MemoryItemDto) -> bool {
    // Records without a controlled key are addressed by title, so renaming the
    // key alone cannot move a rule away from its protected predecessor.
    let keys = |item: &MemoryItemDto| {
        [
            Some(normalize_key(&item.title)),
            evidence_text(item, "topic_key").map(normalize_key),
        ]
    };
    let other = keys(b);
    keys(a)
        .iter()
        .flatten()
        .any(|key| other.iter().flatten().any(|k| k == key))
}

fn condition(item: &MemoryItemDto) -> Option<String> {
    evidence_text(item, "applies_when").map(normalize_text)
}

/// Digest of everything a reviewer or user approves. Citations are left out:
/// another source for the same text does not change what was approved.
pub fn memory_digest(item: &MemoryItemDto) -> Result<String> {
    use sha2::{Digest, Sha256};
    let bound = serde_json::to_string(&json!([
        item.scope,
        item.repo_cwd,
        item.kind,
        item.title,
        item.content,
        item.tags,
        evidence_text(item, "topic_key"),
        evidence_text(item, "applies_when"),
        requires_user_confirmation(item),
    ]))?;
    Ok(format!("{:x}", Sha256::digest(bound.as_bytes())))
}

/// A user's approval of the exact versions they were shown. Like [`Curator`],
/// it is built by the host from an authenticated user action, never by a tool.
#[derive(Clone, Debug)]
pub struct MemoryApproval {
    candidate: (String, String),
    prior: Option<(String, String)>,
    lower_protection: bool,
}

impl MemoryApproval {
    /// `prior` is the active item to replace; `None` approves a plain commit.
    pub fn new(candidate: &MemoryItemDto, prior: Option<&MemoryItemDto>) -> Result<Self> {
        let bind = |item: &MemoryItemDto| Ok::<_, Error>((item.id.clone(), memory_digest(item)?));
        Ok(Self {
            candidate: bind(candidate)?,
            prior: prior.map(bind).transpose()?,
            lower_protection: false,
        })
    }

    /// The same approval from the ids and [`memory_digest`]s the user was shown.
    pub fn from_shown(candidate: (String, String), prior: Option<(String, String)>) -> Self {
        Self {
            candidate,
            prior,
            lower_protection: false,
        }
    }

    /// The user explicitly agreed that later versions need no user confirmation.
    pub fn lowering_protection(mut self) -> Self {
        self.lower_protection = true;
        self
    }
}

fn load_memory(db: &Connection, id: &str) -> Result<MemoryItemDto> {
    use rusqlite::OptionalExtension;
    db.query_row(
        &format!("SELECT {COLUMNS} FROM memory_items m WHERE m.id=?1"),
        [id],
        read_memory,
    )
    .optional()?
    .ok_or(Error::NotFound)
}

/// Other items in the same scope plus global ones, oldest first. Run history
/// is per Run and never competes with a rule.
fn neighbours(db: &Connection, item: &MemoryItemDto) -> Result<Vec<MemoryItemDto>> {
    if item.scope == MemoryScope::Run {
        return Ok(Vec::new());
    }
    let mut stmt = db.prepare(&format!(
        "SELECT {COLUMNS} FROM memory_items m WHERE m.id!=?1 AND (m.scope='global'
           OR (m.scope='project' AND ?2='project' AND m.repo_cwd=?3)) ORDER BY m.rowid"
    ))?;
    let items = stmt
        .query_map(
            params![item.id, enum_value(item.scope)?, item.repo_cwd],
            read_memory,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(items)
}

/// Published protected records on this topic, including archived and replaced
/// ones: ending a rule does not lift the confirmation its topic needs.
fn topic_protection(item: &MemoryItemDto, others: &[MemoryItemDto]) -> Vec<String> {
    let published = || {
        others
            .iter()
            .filter(|o| o.status != MemoryStatus::Candidate)
    };
    let released: Vec<&str> = published()
        .filter_map(|o| evidence_field(o, PROTECTION_RELEASED)?.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    published()
        .filter(|o| {
            requires_user_confirmation(o)
                && same_topic(item, o)
                && !released.contains(&o.id.as_str())
        })
        .map(|o| o.id.clone())
        .collect()
}

/// Two rules with a controlled key may not both be active for one condition.
/// Titles alone are too vague to refuse older free-text records.
fn competes_with_active(item: &MemoryItemDto, active: &MemoryItemDto) -> bool {
    let (a, b) = (condition(item), condition(active));
    active.status == MemoryStatus::Verified
        && active.scope == item.scope
        && (evidence_text(item, "topic_key").is_some()
            || evidence_text(active, "topic_key").is_some())
        && same_topic(item, active)
        && (a.is_none() || b.is_none() || a == b)
}

fn authorize_curation(item: &MemoryItemDto, repo: &str, actor: Curator) -> Result<()> {
    let in_scope = item.repo_cwd.as_deref() == Some(repo)
        || (item.scope == MemoryScope::Global && actor == Curator::User);
    if !in_scope || (actor != Curator::User && requires_user_confirmation(item)) {
        return Err(Error::ConflictError);
    }
    Ok(())
}

impl Store {
    /// Draft a correction only from a persisted user message in the selected project.
    pub fn draft_correction(
        &self,
        session: &str,
        message: i64,
        kind: MemoryKind,
        title: &str,
        content: &str,
    ) -> Result<MemoryItemDto> {
        if !matches!(
            kind,
            MemoryKind::Constraint | MemoryKind::Preference | MemoryKind::Pitfall
        ) || title.trim().is_empty()
            || title.len() > 256
            || content.trim().is_empty()
            || content.len() > 4096
        {
            return Err(Error::Invalid("invalid correction draft"));
        }
        let (session, title, content) = (session.to_owned(), title.to_owned(), content.to_owned());
        self.write(move|db|{
            use rusqlite::OptionalExtension;
            let row:Option<(String,Option<i64>)>=db.query_row("SELECT s.repo_cwd,m.turn_id FROM messages m
                JOIN sessions s ON s.id=m.session_id WHERE m.id=?1 AND m.session_id=?2 AND m.source='user'",
                params![message,session],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            let Some((repo,turn))=row else{return Err(Error::NotFound);};
            let id=new_id('m');
            let blob = memory_embedding_blob(&title, &content, &[]);
            db.execute("INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,evidence_json,status,created_by,
                source_turn_id,embedding_blob,created_at,updated_at) VALUES(?1,'project',?2,?3,?4,?5,?6,'candidate','user',?7,?8,?9,?9)",
                params![id,repo,enum_value(kind)?,title,content,json!({"source_msg_id":message,"requires_user_confirmation":true}).to_string(),turn,blob,now(db)?])?;
            publish_memory(db,&id)
        })
    }

    pub fn curate_memory(
        &self,
        repo: &str,
        id: &str,
        actor: Curator,
        action: MemoryAction,
    ) -> Result<MemoryItemDto> {
        let (repo, id) = (repo.to_owned(), id.to_owned());
        self.write(move |db| curate(db, &repo, &id, actor, action, false))
    }

    /// Commit or supersede with a user approval that holds only for the exact
    /// versions it was built from. Any change since then refuses the approval.
    pub fn curate_memory_approved(
        &self,
        repo: &str,
        approval: MemoryApproval,
    ) -> Result<MemoryItemDto> {
        let repo = repo.to_owned();
        self.write(move |db| {
            for (id, digest) in std::iter::once(&approval.candidate).chain(&approval.prior) {
                if memory_digest(&load_memory(db, id)?)? != *digest {
                    return Err(Error::ConflictError);
                }
            }
            let action = match approval.prior {
                Some((prior, _)) => MemoryAction::Supersede(prior),
                None => MemoryAction::Commit,
            };
            curate(
                db,
                &repo,
                &approval.candidate.0,
                Curator::User,
                action,
                approval.lower_protection,
            )
        })
    }
}

/// The one publication check. Runs inside the caller's write transaction, so
/// both versions, their protection and the active set are read consistently.
fn curate(
    db: &Connection,
    repo: &str,
    id: &str,
    actor: Curator,
    action: MemoryAction,
    lower_protection: bool,
) -> Result<MemoryItemDto> {
    let item = load_memory(db, id)?;
    authorize_curation(&item, repo, actor)?;
    let stamp = now(db)?;
    let prior = match action {
        MemoryAction::Archive => {
            if matches!(
                item.status,
                MemoryStatus::Archived | MemoryStatus::Superseded
            ) {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE memory_items SET status='archived',updated_at=?2 WHERE id=?1",
                params![id, stamp],
            )?;
            return publish_memory(db, id);
        }
        MemoryAction::Commit => None,
        MemoryAction::Supersede(prior) if prior == id => return Err(Error::ConflictError),
        MemoryAction::Supersede(prior) => Some(load_memory(db, &prior)?),
    };
    if item.status != MemoryStatus::Candidate {
        return Err(Error::ConflictError);
    }
    if let Some(old) = &prior {
        authorize_curation(old, repo, actor)?;
        if old.scope != item.scope
            || old.repo_cwd != item.repo_cwd
            || old.kind != item.kind
            || old.status != MemoryStatus::Verified
        {
            return Err(Error::ConflictError);
        }
    }
    let prior_id = prior.as_ref().map(|old| old.id.as_str());
    let others = neighbours(db, &item)?;
    if others
        .iter()
        .any(|o| Some(o.id.as_str()) != prior_id && competes_with_active(&item, o))
    {
        return Err(Error::ConflictError);
    }
    let mut protection = topic_protection(&item, &others);
    if let Some(old) = prior.as_ref().filter(|old| requires_user_confirmation(old)) {
        if !protection.contains(&old.id) {
            protection.push(old.id.clone());
        }
    }
    if actor != Curator::User && (!protection.is_empty() || !hub_may_review(&item)) {
        return Err(Error::ConflictError);
    }

    // Committing a retrospective lesson is the Hub's review of it; record that.
    let hub_signed = (actor == Curator::Hub
        && evidence_text(&item, "source") == Some(RETROSPECTIVE))
    .then(|| memory_digest(&item))
    .transpose()?;
    // Confirming this version does not grant permission to downgrade future versions.
    // Carry the guard forward, never the old item's evidence or provenance.
    let evidence = if lower_protection {
        Some(edit_evidence(&item, |fields| {
            fields.insert("requires_user_confirmation".into(), Value::Bool(false));
            fields.insert(PROTECTION_LOWERED.into(), Value::Bool(true));
            fields.insert(PROTECTION_RELEASED.into(), json!(protection));
        })?)
    } else if !protection.is_empty() || evidence_field(&item, CURATION_STATE).is_some() {
        Some(edit_evidence(&item, |fields| {
            if !protection.is_empty() {
                fields.insert("requires_user_confirmation".into(), Value::Bool(true));
            }
            if let Some(digest) = hub_signed {
                fields.insert(
                    "review".into(),
                    json!({"reviewer_role": "hub", "content_digest": digest}),
                );
            }
        })?)
    } else {
        None
    };
    if let Some(prior) = prior_id {
        db.execute(
            "UPDATE memory_items SET status='superseded',updated_at=?2 WHERE id=?1",
            params![prior, stamp],
        )?;
        publish_memory(db, prior)?;
    }
    let blob = memory_embedding_blob(&item.title, &item.content, &item.tags);
    db.execute(
        "UPDATE memory_items SET status='verified',supersedes_id=COALESCE(?2,supersedes_id),
           embedding_blob=COALESCE(embedding_blob,?4),evidence_json=COALESCE(?5,evidence_json),
           updated_at=?3 WHERE id=?1",
        params![id, prior_id, stamp, blob, evidence.map(|e| e.to_string())],
    )?;
    publish_memory(db, id)
}

/// Evidence of an item about to change state, without the open-review markers.
fn edit_evidence(
    item: &MemoryItemDto,
    edit: impl FnOnce(&mut serde_json::Map<String, Value>),
) -> Result<Value> {
    let mut evidence = item.evidence.clone().unwrap_or_else(|| json!({}));
    let fields = evidence.as_object_mut().ok_or(Error::ConflictError)?;
    fields.remove(CURATION_STATE);
    fields.remove(CONFLICTS_WITH);
    edit(fields);
    Ok(evidence)
}

fn publish_memory(db: &Connection, id: &str) -> Result<MemoryItemDto> {
    let item = db.query_row(
        &format!("SELECT {COLUMNS} FROM memory_items m WHERE m.id=?1"),
        [id],
        read_memory,
    )?;
    Store::append_change(db, ChangeTopic::Memory, id, &serde_json::to_value(&item)?)?;
    Ok(item)
}

impl Store {
    pub fn draft_run_correction(
        &self,
        repo: &str,
        run: &str,
        kind: MemoryKind,
        title: &str,
        content: &str,
    ) -> Result<MemoryItemDto> {
        if !matches!(
            kind,
            MemoryKind::Constraint | MemoryKind::Preference | MemoryKind::Pitfall
        ) || title.trim().is_empty()
            || title.len() > 256
            || content.trim().is_empty()
            || content.len() > 4096
        {
            return Err(Error::Invalid("invalid correction draft"));
        }
        let (repo, run, title, content) = (
            repo.to_owned(),
            run.to_owned(),
            title.to_owned(),
            content.to_owned(),
        );
        self.write(move|db|{
            use rusqlite::OptionalExtension;
            let decision:Option<String>=db.query_row("SELECT resolution FROM runs WHERE id=?1 AND repo_cwd=?2
                AND resolution IN ('fail','allow_retry')",params![run,repo],|r|r.get(0)).optional()?;
            let Some(decision)=decision else{return Err(Error::NotFound);};
            let id=new_id('m');
            let blob = memory_embedding_blob(&title, &content, &[]);
            db.execute("INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,evidence_json,status,created_by,
                source_run_id,embedding_blob,created_at,updated_at) VALUES(?1,'project',?2,?3,?4,?5,?6,'candidate','user',?7,?8,?9,?9)",
                params![id,repo,enum_value(kind)?,title,content,json!({"run_id":run,"resolution":decision,"requires_user_confirmation":true}).to_string(),run,blob,now(db)?])?;
            publish_memory(db,&id)
        })
    }
}

const CURATION_STATE: &str = "curation_state";
const CONFLICTS_WITH: &str = "conflicts_with";
const RETROSPECTIVE: &str = "stage_retrospective";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageRetroCategory {
    Engineering,
    Review,
    Scheduling,
    Direction,
    Permission,
    MandatoryGate,
}

/// Label of the report line with which a review signs one lesson's digest.
pub const LESSON_DIGEST_LABEL: &str = "LESSON-DIGEST";

/// Points at a stored review and proves nothing by itself: the session must be
/// that of an accepted `review_only` Run of the project whose report approves and
/// has the line `LESSON-DIGEST: <content_digest>`. The digest binds the review to
/// one text, scope and condition.
#[derive(Clone, Debug)]
pub struct StageRetroReview {
    pub reviewer_session_id: String,
    pub content_digest: String,
}

/// One lesson from a report. The host fills in the identities and event key.
#[derive(Clone, Debug)]
pub struct StageRetroCandidate {
    /// Stable per lesson: a replay of the event sends the same key and content.
    pub source_event_key: String,
    pub source_run_id: Option<String>,
    pub author_session_id: String,
    pub scope: MemoryScope,
    pub kind: MemoryKind,
    pub category: StageRetroCategory,
    /// Asks for user confirmation even when the category would not.
    pub protected: bool,
    pub topic_key: String,
    pub applies_when: Option<String>,
    pub title: String,
    /// The conclusion. Values and negation belong here, not in the topic key.
    pub content: String,
    pub tags: Vec<String>,
    pub evidence_refs: Vec<String>,
    pub review: Option<StageRetroReview>,
}

impl StageRetroCandidate {
    fn needs_user(&self) -> bool {
        self.protected
            || self.scope == MemoryScope::Global
            || matches!(
                self.category,
                StageRetroCategory::Direction
                    | StageRetroCategory::Permission
                    | StageRetroCategory::MandatoryGate
            )
            || matches!(
                self.kind,
                MemoryKind::Decision | MemoryKind::Constraint | MemoryKind::Preference
            )
    }

    /// The unsaved item, so reviewers and the store digest the same fields.
    fn draft(&self, repo: &str) -> MemoryItemDto {
        MemoryItemDto {
            id: String::new(),
            scope: self.scope,
            repo_cwd: (self.scope != MemoryScope::Global).then(|| repo.to_owned()),
            kind: self.kind,
            title: self.title.clone(),
            content: self.content.clone(),
            tags: self.tags.clone(),
            evidence: Some(json!({
                "source": RETROSPECTIVE,
                "topic_key": normalize_key(&self.topic_key),
                "applies_when": self.applies_when.as_deref().map(normalize_text),
                "requires_user_confirmation": self.needs_user(),
                "sources": [],
            })),
            status: MemoryStatus::Candidate,
            supersedes_id: None,
            created_by: String::new(),
            source_run_id: self.source_run_id.clone(),
            source_turn_id: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    /// What a reviewer of this lesson must sign in [`StageRetroReview`].
    pub fn digest(&self, repo: &str) -> Result<String> {
        memory_digest(&self.draft(repo))
    }

    fn validate(&self) -> Result<()> {
        validate_memory_text(&self.title, &self.content, &self.tags)?;
        let bounded = |s: &str, max: usize| !s.trim().is_empty() && s.len() <= max;
        if !bounded(&self.source_event_key, 256)
            || !bounded(&self.topic_key, 128)
            || self.applies_when.as_deref().is_some_and(|c| !bounded(c, 1024))
            || self.evidence_refs.len() > 32
            || self.evidence_refs.iter().any(|r| !bounded(r, 1024))
            // Run facts and receipts come from the host's own checks only.
            || self.scope == MemoryScope::Run
            || self.kind == MemoryKind::Receipt
        {
            return Err(Error::Invalid("invalid stage retrospective candidate"));
        }
        Ok(())
    }
}

/// How the lesson was matched against the ledger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageRetroIntake {
    Created,
    /// The event was filed before; nothing was added.
    Replayed,
    /// An item with the same conclusion gained this source as a citation.
    Merged,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StageRetroOutcome {
    /// Verified by this call: a stored independent review, proven authors,
    /// citations that resolve, no conflict.
    Promoted,
    /// Candidate: proof of the evidence, authors or independent review is missing.
    NeedsReview,
    /// Candidate: only the user can confirm it.
    AwaitingUser,
    /// Candidate: the named item reaches another conclusion on this topic.
    Conflict { with: String },
    /// The item had already left the candidate state, which is kept.
    AlreadyDecided,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StageRetroDecision {
    pub item: MemoryItemDto,
    pub intake: StageRetroIntake,
    pub outcome: StageRetroOutcome,
}

fn sources(item: &MemoryItemDto) -> &[Value] {
    evidence_field(item, "sources")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn cited(item: &MemoryItemDto) -> bool {
    sources(item).iter().any(|s| {
        s["evidence_refs"]
            .as_array()
            .is_some_and(|refs| !refs.is_empty())
    })
}

/// The Hub may not sign off a retrospective lesson it co-wrote or that cites
/// nothing. Other candidates keep their existing rule.
fn hub_may_review(item: &MemoryItemDto) -> bool {
    evidence_text(item, "source") != Some(RETROSPECTIVE)
        || (cited(item) && sources(item).iter().all(|s| s["author_role"] != "hub"))
}

/// Role, author label and project of a session, from the ledger.
fn session_actor(db: &Connection, session: &str) -> Result<Option<(String, String, String)>> {
    use rusqlite::OptionalExtension;
    Ok(db
        .query_row(
            "SELECT role,COALESCE(vendor,role),repo_cwd FROM sessions WHERE id=?1",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

/// The report in the receipt the host accepted for a Run of this project.
/// `review_only` also requires a finished review that no person resolved by hand.
fn accepted_report(
    db: &Connection,
    repo: &str,
    run: &str,
    review_only: bool,
) -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(db
        .query_row(
            "SELECT json_extract(x.payload_json,'$.report') FROM runs r JOIN results x
               ON x.run_id=r.id AND x.attempt_id=r.accepted_attempt_id AND x.accepted=1
             WHERE r.id=?1 AND r.repo_cwd=?2 AND r.status='done' AND (?3=0 OR (r.review_only=1
               AND r.result_source='agent' AND r.detail IS NULL AND r.resolution IS NULL))",
            params![run, repo, review_only],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .filter(|report| !report.trim().is_empty()))
}

/// Resolves `run:<id>`, `run:<id>/check:<check id>` and `report:<run id>` against
/// this project's Runs. Any other form cannot be checked and does not resolve.
fn evidence_resolves(db: &Connection, repo: &str, reference: &str) -> Result<bool> {
    let Some((kind, target)) = reference.split_once(':') else {
        return Ok(false);
    };
    if kind == "report" {
        return Ok(accepted_report(db, repo, target, false)?.is_some());
    }
    if kind != "run" {
        return Ok(false);
    }
    let (run, check) = match target.split_once("/check:") {
        Some((_, "")) => return Ok(false),
        Some((run, check)) => (run, Some(check)),
        None => (target, None),
    };
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs r WHERE r.id=?1 AND r.repo_cwd=?2 AND (?3 IS NULL
           OR EXISTS(SELECT 1 FROM test_results t WHERE t.run_id=r.id AND t.check_id=?3)))",
        params![run, repo, check],
        |r| r.get(0),
    )?)
}

/// Every author took part in the stored Run the lesson came from, as its Worker
/// or as the Hub that dispatched it, and every citation resolves. A session id
/// without such a Run is only the caller's word.
fn sources_proven(db: &Connection, repo: &str, item: &MemoryItemDto) -> Result<bool> {
    for source in sources(item) {
        let took_part: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND repo_cwd=?2
               AND ?3 IN (worker_session_id,hub_session_id))",
            params![
                source["run_id"].as_str(),
                repo,
                source["author_session_id"].as_str()
            ],
            |r| r.get(0),
        )?;
        if !took_part {
            return Ok(false);
        }
        for reference in source["evidence_refs"].as_array().into_iter().flatten() {
            if !evidence_resolves(db, repo, reference.as_str().unwrap_or_default())? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// The stored review behind `review`, if it approves exactly this text and its
/// Run neither wrote nor produced any part of the lesson.
fn qualified_review(
    db: &Connection,
    repo: &str,
    item: &MemoryItemDto,
    review: &StageRetroReview,
) -> Result<Option<Value>> {
    use rusqlite::OptionalExtension;
    let run: Option<String> = db
        .query_row(
            "SELECT id FROM runs WHERE worker_session_id=?1",
            [&review.reviewer_session_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(run) = run else {
        return Ok(None);
    };
    let independent = sources(item).iter().all(|s| {
        s["author_session_id"] != review.reviewer_session_id.as_str() && s["run_id"] != run.as_str()
    });
    let digest = memory_digest(item)?;
    if !independent || review.content_digest != digest {
        return Ok(None);
    }
    let Some(report) = accepted_report(db, repo, &run, true)? else {
        return Ok(None);
    };
    if !matches!(
        parse_review_report_verdict(&report),
        Some("APPROVE" | "APPROVE WITH NITS")
    ) || !report_states(&report, LESSON_DIGEST_LABEL, &digest)
    {
        return Ok(None);
    }
    Ok(Some(json!({
        "reviewer_session_id": review.reviewer_session_id,
        "reviewer_role": "reviewer",
        "review_run_id": run,
        "content_digest": digest,
    })))
}

impl Store {
    /// File one stage lesson. Writes only the ledger, never the repository.
    /// Reusing an event key for different content is refused as a conflict.
    pub fn curate_stage_retrospective(
        &self,
        repo: &str,
        candidate: StageRetroCandidate,
    ) -> Result<StageRetroDecision> {
        candidate.validate()?;
        let repo = repo.to_owned();
        self.write(move |db| file_lesson(db, &repo, &candidate))
    }
}

fn file_lesson(
    db: &Connection,
    repo: &str,
    candidate: &StageRetroCandidate,
) -> Result<StageRetroDecision> {
    use rusqlite::OptionalExtension;
    let review = candidate.review.as_ref();
    let (role, author, project) =
        session_actor(db, &candidate.author_session_id)?.ok_or(Error::NotFound)?;
    if project != repo {
        return Err(Error::ConflictError);
    }
    if let Some(run) = &candidate.source_run_id {
        let (run_repo, worker): (String, String) = db
            .query_row(
                "SELECT repo_cwd,worker_session_id FROM runs WHERE id=?1",
                [run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        if run_repo != repo || (role == "worker" && worker != candidate.author_session_id) {
            return Err(Error::ConflictError);
        }
    }

    let draft = candidate.draft(repo);
    let source = json!({
        "event_key": candidate.source_event_key,
        "content_digest": memory_digest(&draft)?,
        "repo_cwd": repo,
        "run_id": candidate.source_run_id,
        "author": author,
        "author_role": role,
        "author_session_id": candidate.author_session_id,
        "evidence_refs": candidate.evidence_refs,
    });
    let others = neighbours(db, &draft)?;

    for item in others.iter().filter(|o| o.scope == draft.scope) {
        let known = sources(item)
            .iter()
            .find(|s| s["event_key"] == source["event_key"] && s["repo_cwd"] == repo);
        if let Some(known) = known {
            if known["content_digest"] != source["content_digest"] {
                return Err(Error::ConflictError);
            }
            return settle_lesson(db, repo, item.clone(), review, StageRetroIntake::Replayed);
        }
    }

    // The same conclusion only gains a citation. A lesson that needs the user
    // never hides inside an ordinary item, and a candidate without recorded
    // authors cannot take part in the independence check.
    let same: Vec<&MemoryItemDto> = others
        .iter()
        .filter(|o| {
            o.scope == draft.scope
                && o.kind == draft.kind
                && same_topic(o, &draft)
                && condition(o) == condition(&draft)
                && normalize_text(&o.content) == normalize_text(&draft.content)
                && (requires_user_confirmation(o) || !candidate.needs_user())
                && o.evidence.as_ref().is_none_or(Value::is_object)
        })
        .collect();
    let target = same
        .iter()
        .find(|o| o.status == MemoryStatus::Verified)
        .or_else(|| {
            same.iter()
                .find(|o| o.status == MemoryStatus::Candidate && !sources(o).is_empty())
        });
    if let Some(&item) = target {
        let mut all = sources(item).to_vec();
        all.push(source);
        let mut item = item.clone();
        let mut evidence = item.evidence.take().unwrap_or_else(|| json!({}));
        evidence["sources"] = Value::Array(all);
        item.evidence = Some(evidence);
        return settle_lesson(db, repo, item, review, StageRetroIntake::Merged);
    }

    let id = new_id('m');
    let mut evidence = draft.evidence.unwrap_or_else(|| json!({}));
    evidence["sources"] = json!([source]);
    db.execute(
        "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,evidence_json,status,
           created_by,source_run_id,embedding_blob,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'candidate',?9,?10,?11,?12,?12)",
        params![
            id,
            enum_value(draft.scope)?,
            draft.repo_cwd,
            enum_value(draft.kind)?,
            draft.title,
            draft.content,
            serde_json::to_string(&draft.tags)?,
            evidence.to_string(),
            author,
            draft.source_run_id,
            memory_embedding_blob(&draft.title, &draft.content, &draft.tags),
            now(db)?
        ],
    )?;
    let item = load_memory(db, &id)?;
    settle_lesson(db, repo, item, review, StageRetroIntake::Created)
}

/// Decide the state of a filed lesson and save it only if something changed.
/// `item` may carry a citation that is not stored yet.
fn settle_lesson(
    db: &Connection,
    repo: &str,
    mut item: MemoryItemDto,
    review: Option<&StageRetroReview>,
    intake: StageRetroIntake,
) -> Result<StageRetroDecision> {
    let mut outcome = StageRetroOutcome::AlreadyDecided;
    if item.status == MemoryStatus::Candidate {
        let others = neighbours(db, &item)?;
        let protected =
            requires_user_confirmation(&item) || !topic_protection(&item, &others).is_empty();
        // Conditions are free text: a different one does not prove the rules
        // are disjoint, so any open or active item on the topic stops promotion.
        let on_topic: Vec<_> = others
            .iter()
            .filter(|o| {
                matches!(o.status, MemoryStatus::Verified | MemoryStatus::Candidate)
                    && same_topic(&item, o)
            })
            .collect();
        let rival = on_topic
            .iter()
            .filter(|o| normalize_text(&o.content) != normalize_text(&item.content))
            .max_by_key(|o| o.status == MemoryStatus::Verified)
            .map(|o| o.id.clone());
        let duplicate = on_topic.iter().any(|o| o.status == MemoryStatus::Verified);
        let mut signed = None;
        outcome = if let Some(with) = rival {
            StageRetroOutcome::Conflict { with }
        } else if protected {
            StageRetroOutcome::AwaitingUser
        } else {
            if let Some(review) = review.filter(|_| cited(&item) && !duplicate) {
                if sources_proven(db, repo, &item)? {
                    signed = qualified_review(db, repo, &item, review)?;
                }
            }
            if signed.is_some() {
                StageRetroOutcome::Promoted
            } else {
                StageRetroOutcome::NeedsReview
            }
        };
        item.evidence = Some(edit_evidence(&item, |fields| {
            if protected {
                fields.insert("requires_user_confirmation".into(), Value::Bool(true));
            }
            if let StageRetroOutcome::Conflict { with } = &outcome {
                fields.insert(CONFLICTS_WITH.into(), json!(with));
            }
            let state = match &outcome {
                StageRetroOutcome::Conflict { .. } => Some("conflict"),
                StageRetroOutcome::AwaitingUser => Some("awaiting_user"),
                StageRetroOutcome::NeedsReview => Some("needs_review"),
                StageRetroOutcome::Promoted | StageRetroOutcome::AlreadyDecided => None,
            };
            if let Some(state) = state {
                fields.insert(CURATION_STATE.into(), json!(state));
            }
            if let Some(signed) = signed {
                fields.insert("review".into(), signed);
            }
        })?);
        if outcome == StageRetroOutcome::Promoted {
            item.status = MemoryStatus::Verified;
        }
    }
    let stored = load_memory(db, &item.id)?;
    if stored.evidence != item.evidence || stored.status != item.status {
        db.execute(
            "UPDATE memory_items SET status=?2,evidence_json=?3,updated_at=?4 WHERE id=?1",
            params![
                item.id,
                enum_value(item.status)?,
                item.evidence.as_ref().map(Value::to_string),
                now(db)?
            ],
        )?;
        item = publish_memory(db, &item.id)?;
    }
    Ok(StageRetroDecision {
        item,
        intake,
        outcome,
    })
}
