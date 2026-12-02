use crate::{decode_enum, enum_value, now, parse_json, Result, Store};
use polyclave_proto::{MergeMode, ProtectedMode, RepoScmSettingDto};
use rusqlite::{params, Connection, OptionalExtension, Row};

pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS repo_scm_settings(
        repo_slug TEXT PRIMARY KEY, protected_mode TEXT, merger_login TEXT, updated_at TEXT NOT NULL
    );",
    )?;
    for (column, definition) in [("merge_mode", "TEXT"), ("extra_sensitive_paths", "TEXT")] {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('repo_scm_settings') WHERE name=?1)",
            [column],
            |row| row.get(0),
        )?;
        if !exists {
            db.execute_batch(&format!(
                "ALTER TABLE repo_scm_settings ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    Ok(())
}

fn setting(row: &Row<'_>) -> rusqlite::Result<RepoScmSettingDto> {
    let mode: Option<String> = row.get(1)?;
    Ok(RepoScmSettingDto {
        repo_slug: row.get(0)?,
        protected_mode: mode.as_deref().map(decode_enum).transpose()?,
        merger_login: row.get(2)?,
        updated_at: row.get(3)?,
        merge_mode: row
            .get::<_, Option<String>>(4)?
            .as_deref()
            .map(decode_enum)
            .transpose()?,
        extra_sensitive_paths: row
            .get::<_, Option<String>>(5)?
            .map(|s| parse_json(s, 5))
            .transpose()?
            .unwrap_or_default(),
    })
}

impl Store {
    pub fn get_repo_scm_setting(&self, slug: &str) -> Result<Option<RepoScmSettingDto>> {
        self.read(|db| Ok(db.query_row("SELECT repo_slug, protected_mode, merger_login, updated_at, merge_mode, extra_sensitive_paths FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)", [slug], setting).optional()?))
    }

    pub fn list_repo_scm_settings(&self) -> Result<Vec<RepoScmSettingDto>> {
        self.read(|db| {
            let mut stmt = db.prepare("SELECT repo_slug, protected_mode, merger_login, updated_at, merge_mode, extra_sensitive_paths FROM repo_scm_settings ORDER BY repo_slug")?;
            let rows = stmt.query_map([], setting)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn set_repo_scm_setting(&self, dto: RepoScmSettingDto) -> Result<RepoScmSettingDto> {
        let mode = Some(dto.merge_mode);
        let paths = Some(dto.extra_sensitive_paths.clone());
        self.patch_repo_scm_setting(dto, mode, paths)
    }

    pub fn patch_repo_scm_setting(
        &self,
        mut dto: RepoScmSettingDto,
        mode: Option<Option<MergeMode>>,
        paths: Option<Vec<String>>,
    ) -> Result<RepoScmSettingDto> {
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
            let existing = db.query_row("SELECT repo_slug, protected_mode, merger_login, updated_at, merge_mode, extra_sensitive_paths FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)", [&dto.repo_slug], setting).optional()?;
            dto.merge_mode = mode.unwrap_or_else(|| existing.as_ref().and_then(|s| s.merge_mode));
            dto.extra_sensitive_paths = paths.unwrap_or_else(|| existing.map(|s| s.extra_sensitive_paths).unwrap_or_default());
            dto.updated_at = now(db)?;
            db.execute("DELETE FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)", [&dto.repo_slug])?;
            if dto.protected_mode.is_none() && dto.merge_mode.is_none() && dto.extra_sensitive_paths.is_empty() {
                return Ok(dto);
            }
            let mode = dto.protected_mode.map(enum_value).transpose()?;
            let merge_mode = dto.merge_mode.map(enum_value).transpose()?;
            let paths = serde_json::to_string(&dto.extra_sensitive_paths)?;
            db.execute("INSERT INTO repo_scm_settings(repo_slug, protected_mode, merger_login, updated_at, merge_mode, extra_sensitive_paths) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![dto.repo_slug, mode, dto.merger_login, dto.updated_at, merge_mode, paths])?;
            Ok(dto)
        })
    }
}

#[cfg(test)]
mod merge_setting_tests {
    use super::*;

    #[test]
    fn upgrades_existing_table_without_changing_version() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA user_version=10; CREATE TABLE repo_scm_settings(repo_slug TEXT PRIMARY KEY, protected_mode TEXT, merger_login TEXT, updated_at TEXT NOT NULL); INSERT INTO repo_scm_settings VALUES ('a/b', NULL, NULL, 'now');").unwrap();
        upgrade(&db).unwrap();
        let dto = db.query_row("SELECT repo_slug, protected_mode, merger_login, updated_at, merge_mode, extra_sensitive_paths FROM repo_scm_settings", [], setting).unwrap();
        assert_eq!(dto.merge_mode, None);
        assert!(dto.extra_sensitive_paths.is_empty());
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            10
        );
    }
}
