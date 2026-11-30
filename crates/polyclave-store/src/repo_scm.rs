use crate::{decode_enum, enum_value, now, Result, Store};
use polyclave_proto::{ProtectedMode, RepoScmSettingDto};
use rusqlite::{params, Connection, OptionalExtension, Row};

pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS repo_scm_settings(
        repo_slug TEXT PRIMARY KEY, protected_mode TEXT, merger_login TEXT, updated_at TEXT NOT NULL
    );",
    )?;
    Ok(())
}

fn setting(row: &Row<'_>) -> rusqlite::Result<RepoScmSettingDto> {
    let mode: Option<String> = row.get(1)?;
    Ok(RepoScmSettingDto {
        repo_slug: row.get(0)?,
        protected_mode: mode.as_deref().map(decode_enum).transpose()?,
        merger_login: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

impl Store {
    pub fn get_repo_scm_setting(&self, slug: &str) -> Result<Option<RepoScmSettingDto>> {
        self.read(|db| Ok(db.query_row("SELECT repo_slug, protected_mode, merger_login, updated_at FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)", [slug], setting).optional()?))
    }

    pub fn list_repo_scm_settings(&self) -> Result<Vec<RepoScmSettingDto>> {
        self.read(|db| {
            let mut stmt = db.prepare("SELECT repo_slug, protected_mode, merger_login, updated_at FROM repo_scm_settings ORDER BY repo_slug")?;
            let rows = stmt.query_map([], setting)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn set_repo_scm_setting(&self, mut dto: RepoScmSettingDto) -> Result<RepoScmSettingDto> {
        let consistent = match dto.protected_mode {
            Some(ProtectedMode::DesignatedMerger) => dto
                .merger_login
                .as_deref()
                .is_some_and(|l| !l.trim().is_empty()),
            _ => dto.merger_login.is_none(),
        };
        if !consistent {
            return Err(crate::Error::Invalid(
                "a designated merger needs a login, and only a designated merger has one",
            ));
        }
        self.write(move |db| {
            dto.updated_at = now(db)?;
            db.execute("DELETE FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)", [&dto.repo_slug])?;
            if let Some(mode) = dto.protected_mode {
                db.execute("INSERT INTO repo_scm_settings(repo_slug, protected_mode, merger_login, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(repo_slug) DO UPDATE SET protected_mode=excluded.protected_mode, merger_login=excluded.merger_login, updated_at=excluded.updated_at", params![dto.repo_slug, enum_value(mode)?, dto.merger_login, dto.updated_at])?;
            }
            Ok(dto)
        })
    }
}
