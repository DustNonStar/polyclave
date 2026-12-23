use crate::{decode_enum, now, Error, Result, Store};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_control_state (
  repo_cwd                 TEXT PRIMARY KEY,
  control_mode             TEXT NOT NULL DEFAULT 'internal_hub' CHECK(control_mode IN ('internal_hub', 'external_hub')),
  control_epoch            INTEGER NOT NULL DEFAULT 1,
  primary_controller_kind  TEXT NOT NULL DEFAULT 'internal_hub',
  primary_controller_label TEXT NOT NULL DEFAULT '',
  updated_at               TEXT NOT NULL
);";

pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(SCHEMA)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    #[default]
    InternalHub,
    ExternalHub,
}

impl ControlMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InternalHub => "internal_hub",
            Self::ExternalHub => "external_hub",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectControlState {
    pub repo_cwd: String,
    pub control_mode: ControlMode,
    pub control_epoch: i64,
    pub primary_controller_kind: String,
    pub primary_controller_label: String,
    pub updated_at: String,
}

fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = path.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        path.to_owned()
    }
}

pub(crate) fn repo_cwd_variants(repo_cwd: &str) -> Result<[String; 3]> {
    let trimmed = repo_cwd.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid("repo_cwd must not be empty"));
    }
    let raw = trimmed.to_owned();
    let canonical_raw = std::fs::canonicalize(trimmed)
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| raw.clone());
    let canonical_clean = strip_windows_verbatim_prefix(&canonical_raw);
    Ok([canonical_clean, canonical_raw, raw])
}

fn default_state(repo_cwd: String) -> ProjectControlState {
    ProjectControlState {
        repo_cwd,
        control_mode: ControlMode::InternalHub,
        control_epoch: 1,
        primary_controller_kind: ControlMode::InternalHub.as_str().to_owned(),
        primary_controller_label: String::new(),
        updated_at: String::new(),
    }
}

pub(crate) fn read_state(db: &Connection, repo_cwd: &str) -> Result<ProjectControlState> {
    let [canonical_clean, canonical_raw, raw] = repo_cwd_variants(repo_cwd)?;
    let row = db
        .query_row(
            "SELECT repo_cwd, control_mode, control_epoch, primary_controller_kind, primary_controller_label, updated_at
             FROM project_control_state
             WHERE repo_cwd=?1 OR repo_cwd=?2 OR repo_cwd=?3
             ORDER BY CASE
                 WHEN repo_cwd=?1 THEN 0
                 WHEN repo_cwd=?2 THEN 1
                 ELSE 2
             END
             LIMIT 1",
            params![canonical_clean, canonical_raw, raw],
            |r| {
                let mode: String = r.get(1)?;
                Ok(ProjectControlState {
                    repo_cwd: r.get(0)?,
                    control_mode: decode_enum(&mode)?,
                    control_epoch: r.get(2)?,
                    primary_controller_kind: r.get(3)?,
                    primary_controller_label: r.get(4)?,
                    updated_at: r.get(5)?,
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_else(|| default_state(canonical_clean)))
}

fn is_external_hub_mode_conn(db: &Connection, repo_cwd: &str) -> Result<bool> {
    Ok(read_state(db, repo_cwd)?.control_mode == ControlMode::ExternalHub)
}

impl Store {
    pub fn get_project_control_state(&self, repo_cwd: &str) -> Result<ProjectControlState> {
        let repo_cwd = repo_cwd.to_owned();
        self.read(move |db| read_state(db, &repo_cwd))
    }

    pub fn set_project_control_state(
        &self,
        repo_cwd: &str,
        mode: ControlMode,
        expected_epoch: Option<i64>,
        controller_label: Option<&str>,
    ) -> Result<ProjectControlState> {
        let [canonical_clean, canonical_raw, raw] = repo_cwd_variants(repo_cwd)?;
        let label = controller_label.unwrap_or_default().trim().to_owned();
        self.write(move |db| {
            let current = read_state(db, &raw)?;
            if let Some(expected) = expected_epoch {
                if current.control_epoch != expected {
                    return Err(Error::ConflictError);
                }
            }
            let next_epoch = current
                .control_epoch
                .checked_add(1)
                .ok_or(Error::ConflictError)?;
            let updated_at = now(db)?;
            let kind = mode.as_str().to_owned();
            // Collapse any alias variant row into the canonical key within this transaction.
            if current.repo_cwd != canonical_clean {
                db.execute(
                    "DELETE FROM project_control_state WHERE repo_cwd=?1 OR repo_cwd=?2 OR repo_cwd=?3",
                    params![canonical_clean, canonical_raw, raw],
                )?;
            }
            db.execute(
                "INSERT INTO project_control_state(
                     repo_cwd, control_mode, control_epoch, primary_controller_kind, primary_controller_label, updated_at
                 ) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(repo_cwd) DO UPDATE SET
                     control_mode=excluded.control_mode,
                     control_epoch=excluded.control_epoch,
                     primary_controller_kind=excluded.primary_controller_kind,
                     primary_controller_label=excluded.primary_controller_label,
                     updated_at=excluded.updated_at",
                params![canonical_clean, &kind, next_epoch, &kind, &label, &updated_at],
            )?;
            Ok(ProjectControlState {
                repo_cwd: canonical_clean,
                control_mode: mode,
                control_epoch: next_epoch,
                primary_controller_kind: kind,
                primary_controller_label: label,
                updated_at,
            })
        })
    }

    pub fn is_external_hub_mode(&self, repo_cwd: &str) -> Result<bool> {
        let repo_cwd = repo_cwd.to_owned();
        self.read(move |db| is_external_hub_mode_conn(db, &repo_cwd))
    }

    pub fn session_is_external_hub_mode(&self, session_id: &str) -> Result<bool> {
        let session_id = session_id.to_owned();
        self.read(move |db| {
            let repo_cwd: Option<String> = db
                .query_row(
                    "SELECT repo_cwd FROM sessions WHERE id=?1",
                    [&session_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(repo_cwd) = repo_cwd else {
                return Ok(false);
            };
            is_external_hub_mode_conn(db, &repo_cwd)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_transitions_and_stale_epoch_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("control.sqlite")).unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let repo_str = repo.to_str().unwrap();
        let canonical = std::fs::canonicalize(&repo)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let expected_repo_cwd = strip_windows_verbatim_prefix(&canonical);

        let initial = store.get_project_control_state(repo_str).unwrap();
        assert_eq!(initial.repo_cwd, expected_repo_cwd);
        assert_eq!(initial.control_mode, ControlMode::InternalHub);
        assert_eq!(initial.control_epoch, 1);
        assert_eq!(initial.primary_controller_kind, "internal_hub");
        assert_eq!(initial.primary_controller_label, "");
        assert!(!store.is_external_hub_mode(repo_str).unwrap());

        // Stale expected_epoch against default epoch 1 fails.
        assert!(matches!(
            store.set_project_control_state(repo_str, ControlMode::ExternalHub, Some(2), None),
            Err(Error::ConflictError)
        ));

        // Transition to external_hub with matching expected_epoch=1.
        let ext = store
            .set_project_control_state(
                repo_str,
                ControlMode::ExternalHub,
                Some(1),
                Some("  lead-codex  "),
            )
            .unwrap();
        assert_eq!(ext.control_mode, ControlMode::ExternalHub);
        assert_eq!(ext.control_epoch, 2);
        assert_eq!(ext.primary_controller_kind, "external_hub");
        assert_eq!(ext.primary_controller_label, "lead-codex");
        assert!(!ext.updated_at.is_empty());
        assert!(store.is_external_hub_mode(repo_str).unwrap());
        assert!(store.is_external_hub_mode(&canonical).unwrap());

        // Re-using epoch 1 conflicts and leaves state untouched.
        assert!(matches!(
            store.set_project_control_state(repo_str, ControlMode::InternalHub, Some(1), None),
            Err(Error::ConflictError)
        ));
        assert_eq!(store.get_project_control_state(repo_str).unwrap(), ext);

        // Session lookup follows session's repo_cwd.
        let (hub_id, _) = store.project_hub(repo_str, "Hub").unwrap();
        assert!(store.session_is_external_hub_mode(&hub_id).unwrap());
        assert!(!store
            .session_is_external_hub_mode("missing-session")
            .unwrap());

        // Switch back to internal_hub with epoch=2.
        let back = store
            .set_project_control_state(repo_str, ControlMode::InternalHub, Some(2), None)
            .unwrap();
        assert_eq!(back.control_mode, ControlMode::InternalHub);
        assert_eq!(back.control_epoch, 3);
        assert_eq!(back.primary_controller_kind, "internal_hub");
        assert_eq!(back.primary_controller_label, "");
        assert!(!store.is_external_hub_mode(repo_str).unwrap());
        assert!(!store.session_is_external_hub_mode(&hub_id).unwrap());

        // Update without expected_epoch still increments control_epoch.
        let again = store
            .set_project_control_state(repo_str, ControlMode::ExternalHub, None, Some("ext"))
            .unwrap();
        assert_eq!(again.control_epoch, 4);
    }

    #[test]
    fn empty_repo_cwd_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("control.sqlite")).unwrap();
        assert!(matches!(
            store.get_project_control_state("   "),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            store.set_project_control_state("", ControlMode::ExternalHub, None, None),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn upgrades_existing_db_without_project_control_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        {
            let _store = Store::open(&path).unwrap();
        }
        // Drop the table to simulate an existing v11 DB created before this migration.
        let conn = Connection::open(&path).unwrap();
        conn.execute("DROP TABLE project_control_state", [])
            .unwrap();
        drop(conn);

        let reopened = Store::open(&path).unwrap();
        let state = reopened.get_project_control_state("/legacy").unwrap();
        assert_eq!(state.control_mode, ControlMode::InternalHub);
        assert_eq!(state.control_epoch, 1);
    }

    #[test]
    fn serde_uses_snake_case_control_modes() {
        assert_eq!(
            serde_json::to_string(&ControlMode::InternalHub).unwrap(),
            "\"internal_hub\""
        );
        assert_eq!(
            serde_json::to_string(&ControlMode::ExternalHub).unwrap(),
            "\"external_hub\""
        );
        assert!(serde_json::from_str::<ControlMode>("\"hybrid_hub\"").is_err());
    }
}
