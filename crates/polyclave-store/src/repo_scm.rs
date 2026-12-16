use crate::{decode_enum, enum_value, now, parse_json, Result, Store};
use polyclave_proto::{MergeMode, ProtectedMode, RepoScmSettingDto};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CiMode {
    #[default]
    Required,
    All,
}

/// Names not explicitly opted out still block when pending or failed.
/// Neither this policy nor a local pass overrides a requirement from GitHub.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
pub struct RepoCiPolicy {
    pub mode: CiMode,
    pub required: Vec<String>,
    pub optional: Vec<String>,
    pub no_remote_ci: bool,
}

impl RepoCiPolicy {
    fn validate(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        if (self.no_remote_ci && (!self.required.is_empty() || !self.optional.is_empty()))
            || self.required.len() + self.optional.len() > 200
            || self.required.iter().chain(&self.optional).any(|name| {
                name.is_empty()
                    || name.len() > 200
                    || name.trim() != name
                    || name.chars().any(char::is_control)
                    || !seen.insert(name.to_ascii_lowercase())
            })
        {
            return Err(crate::Error::Invalid("invalid or ambiguous CI policy"));
        }
        Ok(())
    }
}

fn ci_policy(db: &Connection, slug: &str) -> Result<RepoCiPolicy> {
    let saved: Option<String> = db
        .query_row(
            "SELECT ci_policy FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)",
            [slug],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let policy: RepoCiPolicy = saved
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    policy.validate()?;
    Ok(policy)
}

pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS repo_scm_settings(
        repo_slug TEXT PRIMARY KEY, protected_mode TEXT, merger_login TEXT, updated_at TEXT NOT NULL
    );",
    )?;
    for (column, definition) in [
        ("merge_mode", "TEXT"),
        ("extra_sensitive_paths", "TEXT"),
        ("ci_policy", "TEXT"),
    ] {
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

    pub fn repo_ci_policy(&self, slug: &str) -> Result<RepoCiPolicy> {
        self.read(|db| ci_policy(db, slug))
    }

    pub fn patch_repo_scm_setting(
        &self,
        dto: RepoScmSettingDto,
        mode: Option<Option<MergeMode>>,
        paths: Option<Vec<String>>,
    ) -> Result<RepoScmSettingDto> {
        self.patch_repo_scm_with_ci(dto, mode, paths, None)
            .map(|(dto, _)| dto)
    }

    pub fn patch_repo_scm_with_ci(
        &self,
        mut dto: RepoScmSettingDto,
        mode: Option<Option<MergeMode>>,
        paths: Option<Vec<String>>,
        ci: Option<RepoCiPolicy>,
    ) -> Result<(RepoScmSettingDto, RepoCiPolicy)> {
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
            // A CI-only edit must not silently clear a project's merger.
            if ci.is_some() && dto.protected_mode.is_none() {
                if let Some(saved)=existing.as_ref() {
                    dto.protected_mode=saved.protected_mode;
                    dto.merger_login=saved.merger_login.clone();
                }
            }
            dto.merge_mode = mode.unwrap_or_else(|| existing.as_ref().and_then(|s| s.merge_mode));
            dto.extra_sensitive_paths = paths.unwrap_or_else(|| existing.map(|s| s.extra_sensitive_paths).unwrap_or_default());
            let previous = ci_policy(db, &dto.repo_slug)?;
            let ci = ci.unwrap_or_else(|| previous.clone());
            ci.validate()?;
            // Do not change the contract under an in-flight or armed merge.
            if ci != previous && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pr_gates WHERE lower(repo_slug)=lower(?1)
                    AND (auto_merge_armed=1 OR remote_intent IS NOT NULL OR status='approved'))",
                [&dto.repo_slug], |r|r.get::<_,bool>(0))? {
                return Err(crate::Error::ConflictError);
            }
            dto.updated_at = now(db)?;
            db.execute("DELETE FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)", [&dto.repo_slug])?;
            if dto.protected_mode.is_none() && dto.merge_mode.is_none() && dto.extra_sensitive_paths.is_empty() && ci == RepoCiPolicy::default() {
                return Ok((dto,ci));
            }
            let mode = dto.protected_mode.map(enum_value).transpose()?;
            let merge_mode = dto.merge_mode.map(enum_value).transpose()?;
            let paths = serde_json::to_string(&dto.extra_sensitive_paths)?;
            db.execute("INSERT INTO repo_scm_settings(repo_slug, protected_mode, merger_login, updated_at, merge_mode, extra_sensitive_paths, ci_policy) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![dto.repo_slug, mode, dto.merger_login, dto.updated_at, merge_mode, paths, serde_json::to_string(&ci)?])?;
            Ok((dto,ci))
        })
    }
}

#[cfg(test)]
mod merge_setting_tests {
    use super::*;

    #[test]
    fn per_repo_ci_contract_survives_reopen_and_legacy_settings_updates() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("store");
        let dto = RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: None,
            merger_login: None,
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        };
        let policy = RepoCiPolicy {
            mode: CiMode::All,
            optional: vec!["docs".into()],
            required: vec!["compile".into()],
            no_remote_ci: false,
        };
        {
            let store = Store::open(&file).unwrap();
            assert_eq!(
                store.repo_ci_policy("ORG/repo").unwrap(),
                RepoCiPolicy::default()
            );
            store
                .patch_repo_scm_with_ci(dto.clone(), None, None, Some(policy.clone()))
                .unwrap();
            store.set_repo_scm_setting(dto.clone()).unwrap();
        }
        let store = Store::open(file).unwrap();
        assert_eq!(store.repo_ci_policy("ORG/repo").unwrap(), policy);
        assert_eq!(
            store.repo_ci_policy("org/other").unwrap(),
            RepoCiPolicy::default()
        );
        for bad in [
            RepoCiPolicy {
                no_remote_ci: true,
                ..policy.clone()
            },
            RepoCiPolicy {
                optional: vec!["Compile".into()],
                ..policy.clone()
            },
        ] {
            assert!(store
                .patch_repo_scm_with_ci(dto.clone(), None, None, Some(bad))
                .is_err());
        }
        assert_eq!(store.repo_ci_policy("org/repo").unwrap(), policy);
    }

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
