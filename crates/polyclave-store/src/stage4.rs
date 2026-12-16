//! Stage 4 durable state: hybrid memory embeddings,
//! local evolution suggestions (with rollback), Teach-Once local skills, and opt-in
//! community sharing preference.
use crate::{decode_enum, enum_value, new_id, now, parse_json, Error, Result, Store};
use polyclave_proto::{
    ChangeTopic, EvolutionKind, EvolutionStatus, EvolutionSuggestionDto, LocalSkillDto,
    MemoryItemDto, Vendor,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

/// Additive, idempotent Stage 4 schema.
pub(crate) const SCHEMA: &str = "
DROP TABLE IF EXISTS cua_lock_state;

CREATE TABLE IF NOT EXISTS evolution_suggestions (
  id            TEXT PRIMARY KEY,
  kind          TEXT NOT NULL CHECK (kind IN ('routing', 'memory_rule', 'role_brief')),
  title         TEXT NOT NULL,
  rationale     TEXT NOT NULL,
  payload_json  TEXT NOT NULL,
  status        TEXT NOT NULL CHECK (status IN ('proposed', 'applied', 'rolled_back', 'rejected')),
  supersedes_id TEXT REFERENCES evolution_suggestions(id),
  created_at    TEXT NOT NULL,
  updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS local_skills (
  id                  TEXT PRIMARY KEY,
  name                TEXT NOT NULL,
  version             INTEGER NOT NULL CHECK (version >= 1),
  supersedes_id       TEXT REFERENCES local_skills(id),
  description         TEXT NOT NULL,
  body_md             TEXT NOT NULL,
  enabled             INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  synced_vendors_json TEXT NOT NULL DEFAULT '[]',
  created_at          TEXT NOT NULL,
  UNIQUE (name, version)
);

CREATE TABLE IF NOT EXISTS community_preferences (
  singleton  INTEGER PRIMARY KEY CHECK (singleton = 1),
  opt_in     INTEGER NOT NULL DEFAULT 0 CHECK (opt_in IN (0, 1)),
  updated_at TEXT NOT NULL
);
INSERT OR IGNORE INTO community_preferences (singleton, opt_in, updated_at)
VALUES (1, 0, '2026-11-27T00:00:00.000Z');

CREATE TRIGGER IF NOT EXISTS memory_items_invalidate_emb
AFTER UPDATE OF title, content, tags_json ON memory_items
BEGIN
  UPDATE memory_items SET embedding_blob = NULL WHERE rowid = new.rowid;
END;
";

#[derive(Clone, Debug)]
pub struct NewEvolutionSuggestion {
    pub kind: EvolutionKind,
    pub title: String,
    pub rationale: String,
    pub payload_json: Value,
    pub supersedes_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct NewLocalSkill {
    pub name: String,
    pub description: String,
    pub body_md: String,
    pub synced_vendors: Vec<Vendor>,
}

// Applied is ownership evidence for exactly the immutable version and its vendor
// set. Never infer ownership from a pre-upgrade file, even if the bytes match.
pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    let present: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('local_skills') WHERE name='projection')",
        [],
        |r| r.get(0),
    )?;
    if !present {
        db.execute_batch(
            "ALTER TABLE local_skills ADD COLUMN projection TEXT
            CHECK (projection IN ('pending', 'applied', 'repair'));",
        )?;
    }
    Ok(())
}

pub enum SkillChange {
    Save(NewLocalSkill),
    Rollback(String),
    Resume(String),
}

#[derive(Clone, Debug)]
pub struct SkillPlan {
    pub current: Option<LocalSkillDto>,
    pub managed: bool,
    pub target: LocalSkillDto,
    pub retry: bool,
    insert: bool,
}

fn skill_head(
    db: &Connection,
    name: &str,
) -> Result<(Option<LocalSkillDto>, bool, Option<String>)> {
    let mut stmt = db.prepare(
        "SELECT id, enabled, projection FROM local_skills
        WHERE name=?1 AND (enabled=1 OR projection IS NOT NULL)",
    )?;
    let mut rows = stmt.query([name])?;
    let (mut current, mut managed, mut pending) = (None, false, None);
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let state: Option<String> = row.get(2)?;
        match (row.get::<_, bool>(1)?, state.as_deref()) {
            (true, None | Some("applied")) if current.is_none() => {
                managed = state.is_some();
                current = Some(read_skill(db, &id)?);
            }
            (true, Some("repair")) if current.is_none() && pending.is_none() => {
                current = Some(read_skill(db, &id)?);
                managed = true;
                pending = Some(id);
            }
            (false, Some("pending")) if pending.is_none() => pending = Some(id),
            _ => return Err(Error::ConflictError),
        }
    }
    Ok((current, managed, pending))
}

fn plan_skill(db: &Connection, change: SkillChange) -> Result<SkillPlan> {
    let name = match &change {
        SkillChange::Save(input) => {
            if input.name.trim().is_empty() || input.body_md.trim().is_empty() {
                return Err(Error::Invalid("skill name and body_md required"));
            }
            input.name.trim().to_owned()
        }
        SkillChange::Rollback(id) | SkillChange::Resume(id) => read_skill(db, id)?.name,
    };
    let (current, managed, pending) = skill_head(db, &name)?;
    let mut insert = false;
    let target = match change {
        SkillChange::Save(input) => {
            let matches = |skill: &LocalSkillDto| {
                skill.description == input.description
                    && skill.body_md == input.body_md
                    && skill.synced_vendors == input.synced_vendors
            };
            if let Some(id) = &pending {
                let target = read_skill(db, id)?;
                if !matches(&target) {
                    return Err(Error::Refused(
                        "Skill synchronization pending; retry the pending version first".into(),
                    ));
                }
                target
            } else if let Some(active) = current.as_ref().filter(|s| managed && matches(s)) {
                active.clone()
            } else {
                // The historical maximum allocates a number; only the enabled row
                // is the parent, especially after a rollback.
                let max: u32 = db.query_row(
                    "SELECT coalesce(max(version),0) FROM local_skills WHERE name=?1",
                    [&name],
                    |r| r.get(0),
                )?;
                if max > 0 && current.is_none() {
                    return Err(Error::ConflictError);
                }
                insert = true;
                LocalSkillDto {
                    id: new_id('k'),
                    name,
                    version: max.checked_add(1).ok_or(Error::ConflictError)?,
                    supersedes_id: current.as_ref().map(|s| s.id.clone()),
                    description: input.description,
                    body_md: input.body_md,
                    synced_vendors: input.synced_vendors,
                    enabled: false,
                    created_at: now(db)?,
                }
            }
        }
        SkillChange::Rollback(id) => {
            let from = read_skill(db, &id)?;
            let target = read_skill(db, from.supersedes_id.as_deref().unwrap_or(&id))?;
            if target.name != from.name
                || (target.id != id && target.version >= from.version)
                || !current
                    .as_ref()
                    .is_some_and(|c| c.id == id || c.id == target.id)
            {
                return Err(Error::ConflictError);
            }
            target
        }
        SkillChange::Resume(id) => {
            if pending.as_ref() != Some(&id) {
                return Err(Error::ConflictError);
            }
            read_skill(db, &id)?
        }
    };
    if pending.as_ref().is_some_and(|id| id != &target.id) {
        return Err(Error::ConflictError);
    }
    Ok(SkillPlan {
        current,
        managed,
        target,
        retry: pending.is_some(),
        insert,
    })
}

fn insert_skill(db: &Connection, target: &LocalSkillDto) -> Result<()> {
    db.execute(
        "INSERT INTO local_skills
         (id, name, version, supersedes_id, description, body_md, enabled, synced_vendors_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
        params![target.id, target.name, target.version, target.supersedes_id, target.description,
            target.body_md, serde_json::to_string(&target.synced_vendors)?, target.created_at],
    )?;
    Ok(())
}

fn activate_skill(db: &Connection, target: &LocalSkillDto, managed: bool) -> Result<LocalSkillDto> {
    db.execute(
        "UPDATE local_skills SET enabled=0, projection=NULL WHERE name=?1 AND enabled=1",
        [&target.name],
    )?;
    if db.execute(
        "UPDATE local_skills SET enabled=1, projection=?2 WHERE id=?1",
        params![target.id, managed.then_some("applied")],
    )? != 1
    {
        return Err(Error::ConflictError);
    }
    let dto = read_skill(db, &target.id)?;
    Store::append_change(
        db,
        ChangeTopic::Skill,
        &dto.id,
        &serde_json::to_value(&dto)?,
    )?;
    Ok(dto)
}

fn read_evolution(db: &Connection, id: &str) -> Result<EvolutionSuggestionDto> {
    db.query_row(
        "SELECT id, kind, title, rationale, payload_json, status, supersedes_id, created_at, updated_at
         FROM evolution_suggestions WHERE id=?1",
        [id],
        |r| {
            let kind: String = r.get(1)?;
            let status: String = r.get(5)?;
            Ok(EvolutionSuggestionDto {
                id: r.get(0)?,
                kind: decode_enum(&kind)?,
                title: r.get(2)?,
                rationale: r.get(3)?,
                payload_json: parse_json(r.get(4)?, 4)?,
                status: decode_enum(&status)?,
                supersedes_id: r.get(6)?,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NotFound)
}

fn read_skill(db: &Connection, id: &str) -> Result<LocalSkillDto> {
    db.query_row(
        "SELECT id, name, version, supersedes_id, description, body_md, enabled, synced_vendors_json, created_at
         FROM local_skills WHERE id=?1",
        [id],
        |r| {
            Ok(LocalSkillDto {
                id: r.get(0)?,
                name: r.get(1)?,
                version: r.get::<_, u32>(2)?,
                supersedes_id: r.get(3)?,
                description: r.get(4)?,
                body_md: r.get(5)?,
                enabled: r.get::<_, i64>(6)? != 0,
                synced_vendors: parse_json(r.get(7)?, 7)?,
                created_at: r.get(8)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NotFound)
}

/// Deterministic 128-dim unit-normalized FNV-1a hashed character-trigram embedding.
pub fn local_embedding(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0f32; 128];
    let bytes = text.to_lowercase().into_bytes();
    if bytes.is_empty() {
        return vec;
    }
    for win in bytes.windows(3.min(bytes.len())) {
        let mut h = 2166136261u32;
        for &b in win {
            h ^= u32::from(b);
            h = h.wrapping_mul(16777619);
        }
        vec[(h as usize) % 128] += 1.0;
    }
    let norm = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

pub(crate) fn memory_embedding_blob(title: &str, content: &str, tags: &[String]) -> Vec<u8> {
    let combined = if tags.is_empty() {
        format!("{title}\n{content}")
    } else {
        format!("{title}\n{content}\n{}", tags.join(" "))
    };
    encode_f32_le(&local_embedding(&combined))
}

pub(crate) fn encode_f32_le(vec: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vec.len() * 4);
    for &f in vec {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub(crate) fn decode_f32_le(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect()
}

pub(crate) fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom == 0.0 {
        0.0
    } else {
        dot / denom
    }
}

impl Store {
    pub fn store_memory_embedding(&self, memory_id: &str, embedding: &[f32]) -> Result<()> {
        let id = memory_id.to_owned();
        let blob = encode_f32_le(embedding);
        self.write(move |db| {
            let changed = db.execute(
                "UPDATE memory_items SET embedding_blob=?1 WHERE id=?2",
                params![blob, id],
            )?;
            if changed == 0 {
                return Err(Error::NotFound);
            }
            Ok(())
        })
    }

    pub fn hybrid_search_memory(
        &self,
        query_vec: &[f32],
        limit: usize,
    ) -> Result<Vec<(MemoryItemDto, f32)>> {
        let q = query_vec.to_vec();
        self.read(move |db| {
            let mut stmt = db.prepare(&format!(
                "SELECT id, scope, repo_cwd, kind, title, content, tags_json, evidence_json,
                        status, supersedes_id, created_by, source_run_id, source_turn_id,
                        created_at, updated_at, embedding_blob
                 FROM memory_items m
                 WHERE {} AND embedding_blob IS NOT NULL",
                crate::memory::VERIFIED_MEMORY,
            ))?;
            let rows = stmt.query_map([], |r| {
                let scope: String = r.get(1)?;
                let kind: String = r.get(3)?;
                let status: String = r.get(8)?;
                let blob: Vec<u8> = r.get(15)?;
                let dto = MemoryItemDto {
                    id: r.get(0)?,
                    scope: decode_enum(&scope)?,
                    repo_cwd: r.get(2)?,
                    kind: decode_enum(&kind)?,
                    title: r.get(4)?,
                    content: r.get(5)?,
                    tags: parse_json(r.get(6)?, 6)?,
                    evidence: r
                        .get::<_, Option<String>>(7)?
                        .map(|s| parse_json(s, 7))
                        .transpose()?,
                    status: decode_enum(&status)?,
                    supersedes_id: r.get(9)?,
                    created_by: r.get(10)?,
                    source_run_id: r.get(11)?,
                    source_turn_id: r.get(12)?,
                    created_at: r.get(13)?,
                    updated_at: r.get(14)?,
                };
                let score = cosine(&q, &decode_f32_le(&blob));
                Ok((dto, score))
            })?;
            let mut scored = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            scored.sort_by(|a, b| b.1.total_cmp(&a.1));
            scored.truncate(limit.clamp(1, 50));
            Ok(scored)
        })
    }

    pub fn create_evolution_suggestion(
        &self,
        input: NewEvolutionSuggestion,
    ) -> Result<EvolutionSuggestionDto> {
        let id = new_id('e');
        let kind_str = enum_value(input.kind)?;
        let status_str = enum_value(EvolutionStatus::Proposed)?;
        let payload = serde_json::to_string(&input.payload_json)?;
        self.write(move |db| {
            let ts = now(db)?;
            db.execute(
                "INSERT INTO evolution_suggestions
                 (id, kind, title, rationale, payload_json, status, supersedes_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![
                    id,
                    kind_str,
                    input.title,
                    input.rationale,
                    payload,
                    status_str,
                    input.supersedes_id,
                    ts
                ],
            )?;
            let dto = read_evolution(db, &id)?;
            Store::append_change(
                db,
                ChangeTopic::Evolution,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            Ok(dto)
        })
    }

    pub fn list_evolution_suggestions(&self) -> Result<Vec<EvolutionSuggestionDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id, kind, title, rationale, payload_json, status, supersedes_id, created_at, updated_at
                 FROM evolution_suggestions ORDER BY rowid DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                let kind: String = r.get(1)?;
                let status: String = r.get(5)?;
                Ok(EvolutionSuggestionDto {
                    id: r.get(0)?,
                    kind: decode_enum(&kind)?,
                    title: r.get(2)?,
                    rationale: r.get(3)?,
                    payload_json: parse_json(r.get(4)?, 4)?,
                    status: decode_enum(&status)?,
                    supersedes_id: r.get(6)?,
                    created_at: r.get(7)?,
                    updated_at: r.get(8)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        })
    }

    pub fn set_evolution_status(
        &self,
        id: &str,
        status: EvolutionStatus,
    ) -> Result<EvolutionSuggestionDto> {
        let id = id.to_owned();
        let status_str = enum_value(status)?;
        self.write(move |db| {
            let ts = now(db)?;
            let changed = db.execute(
                "UPDATE evolution_suggestions SET status=?1, updated_at=?2 WHERE id=?3",
                params![status_str, ts, id],
            )?;
            if changed == 0 {
                return Err(Error::NotFound);
            }
            let dto = read_evolution(db, &id)?;
            Store::append_change(
                db,
                ChangeTopic::Evolution,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            Ok(dto)
        })
    }

    // Ledger-only callers must never bypass the host's projection coordinator.
    fn ledger_skill(&self, change: SkillChange) -> Result<LocalSkillDto> {
        self.write(move |db| {
            let plan = plan_skill(db, change)?;
            if plan.managed || plan.retry {
                return Err(Error::ConflictError);
            }
            if plan.insert {
                insert_skill(db, &plan.target)?;
            }
            activate_skill(db, &plan.target, false)
        })
    }

    pub fn save_local_skill(&self, input: NewLocalSkill) -> Result<LocalSkillDto> {
        self.ledger_skill(SkillChange::Save(input))
    }

    pub fn rollback_local_skill(&self, id: &str) -> Result<LocalSkillDto> {
        self.ledger_skill(SkillChange::Rollback(id.to_owned()))
    }

    pub fn pending_skill_plan(&self, id: String) -> Result<SkillPlan> {
        self.read(|db| plan_skill(db, SkillChange::Resume(id)))
    }

    pub fn pending_local_skills(&self) -> Result<Vec<String>> {
        self.read(|db| {
            let mut stmt =
                db.prepare("SELECT id FROM local_skills WHERE projection IN ('pending','repair')")?;
            let ids = stmt.query_map([], |r| r.get(0))?;
            Ok(ids.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    /// Check paths outside the writer, then persist an inactive intent. A crash
    /// anywhere before activation leaves the previous head and the intent intact.
    pub fn prepare_local_skill(
        &self,
        change: SkillChange,
        check: impl FnOnce(&SkillPlan) -> Result<()>,
    ) -> Result<SkillPlan> {
        let plan = self.read(|db| plan_skill(db, change))?;
        check(&plan)?;
        if plan.retry {
            return Ok(plan);
        }
        self.write(move |db| {
            let (current, managed, pending) = skill_head(db, &plan.target.name)?;
            if current != plan.current || managed != plan.managed || pending.is_some() {
                return Err(Error::ConflictError);
            }
            if plan.insert {
                insert_skill(db, &plan.target)?;
            }
            if plan.target.enabled && !managed {
                return Err(Error::ConflictError);
            }
            if db.execute(
                "UPDATE local_skills SET projection=CASE WHEN enabled=1 THEN 'repair' ELSE 'pending' END WHERE id=?1 AND enabled=?2",
                params![plan.target.id, plan.target.enabled],
            )? != 1
            {
                return Err(Error::ConflictError);
            }
            Ok(plan)
        })
    }

    pub fn finish_local_skill(&self, plan: &SkillPlan) -> Result<LocalSkillDto> {
        let plan = plan.clone();
        self.write(move |db| {
            let (current, managed, pending) = skill_head(db, &plan.target.name)?;
            if current != plan.current
                || managed != plan.managed
                || read_skill(db, &plan.target.id)? != plan.target
                || pending.as_ref() != Some(&plan.target.id)
            {
                return Err(Error::ConflictError);
            }
            if plan.target.enabled && managed {
                db.execute(
                    "UPDATE local_skills SET projection='applied' WHERE id=?1",
                    [&plan.target.id],
                )?;
                return Ok(plan.target);
            }
            activate_skill(db, &plan.target, true)
        })
    }

    pub fn list_local_skills(&self) -> Result<Vec<LocalSkillDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id, name, version, supersedes_id, description, body_md, enabled, synced_vendors_json, created_at
                 FROM local_skills ORDER BY rowid DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(LocalSkillDto {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    version: r.get::<_, u32>(2)?,
                    supersedes_id: r.get(3)?,
                    description: r.get(4)?,
                    body_md: r.get(5)?,
                    enabled: r.get::<_, i64>(6)? != 0,
                    synced_vendors: parse_json(r.get(7)?, 7)?,
                    created_at: r.get(8)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        })
    }

    pub fn community_opt_in(&self) -> Result<bool> {
        self.read(|db| {
            let v: i64 = db.query_row(
                "SELECT opt_in FROM community_preferences WHERE singleton=1",
                [],
                |r| r.get(0),
            )?;
            Ok(v != 0)
        })
    }

    pub fn set_community_opt_in(&self, opt_in: bool) -> Result<bool> {
        self.write(move |db| {
            let ts = now(db)?;
            db.execute(
                "UPDATE community_preferences SET opt_in=?1, updated_at=?2 WHERE singleton=1",
                params![i64::from(opt_in), ts],
            )?;
            Ok(opt_in)
        })
    }
}
