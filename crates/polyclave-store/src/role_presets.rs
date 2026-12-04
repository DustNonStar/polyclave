use crate::{decode_enum, enum_value, now, parse_json, Error, Result, Store};
use polyclave_proto::{AgentRole, ReviewMode, ReviewPolicyDto, RolePresetDto, ScmPolicy};
use rusqlite::{params, Connection, OptionalExtension};

/// Adds settings tables and columns to both new and existing v10 ledgers.
pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS role_presets(
            role TEXT PRIMARY KEY,
            vendor TEXT NOT NULL,
            model TEXT,
            reasoning_effort TEXT,
            updated_at TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS review_policy(
            id INTEGER PRIMARY KEY CHECK (id = 1),
            mode TEXT NOT NULL,
            blind_seats_json TEXT NOT NULL,
            max_revise_rounds INTEGER NOT NULL DEFAULT 3,
            updated_at TEXT NOT NULL
         );",
    )?;
    ensure_column(
        db,
        "review_policy",
        "max_revise_rounds",
        "INTEGER NOT NULL DEFAULT 3",
    )?;
    ensure_column(db, "review_policy", "scm_policy", "TEXT")?;
    ensure_column(db, "review_policy", "auto_gate_on_done", "INTEGER")?;
    ensure_column(db, "runs", "reasoning_effort", "TEXT")?;
    Ok(())
}

fn ensure_column(db: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    let mut stmt = db.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .any(|name| name == column);
    if !exists {
        db.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
            [],
        )?;
    }
    Ok(())
}

impl Store {
    pub fn get_role_presets(&self) -> Result<Vec<RolePresetDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT role, vendor, model, reasoning_effort, updated_at
                 FROM role_presets ORDER BY role",
            )?;
            let rows = stmt.query_map([], |row| {
                let effort: Option<String> = row.get(3)?;
                Ok(RolePresetDto {
                    role: decode_enum(&row.get::<_, String>(0)?)?,
                    vendor: decode_enum(&row.get::<_, String>(1)?)?,
                    model: row.get(2)?,
                    reasoning_effort: effort.as_deref().map(decode_enum).transpose()?,
                    updated_at: row.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Replaces the preset for this role and assigns a ledger timestamp.
    pub fn upsert_role_preset(&self, mut preset: RolePresetDto) -> Result<RolePresetDto> {
        self.write(move |db| {
            preset.updated_at = now(db)?;
            db.execute(
                "INSERT INTO role_presets(role, vendor, model, reasoning_effort, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(role) DO UPDATE SET vendor=excluded.vendor, model=excluded.model,
                    reasoning_effort=excluded.reasoning_effort, updated_at=excluded.updated_at",
                params![
                    enum_value(preset.role)?,
                    enum_value(preset.vendor)?,
                    preset.model,
                    preset.reasoning_effort.map(enum_value).transpose()?,
                    preset.updated_at,
                ],
            )?;
            Ok(preset)
        })
    }

    pub fn delete_role_preset(&self, role: AgentRole) -> Result<()> {
        self.write(move |db| {
            db.execute(
                "DELETE FROM role_presets WHERE role=?1",
                [enum_value(role)?],
            )?;
            Ok(())
        })
    }

    pub fn get_review_policy(&self) -> Result<ReviewPolicyDto> {
        self.read(|db| {
            let policy = db
                .query_row(
                    "SELECT mode, blind_seats_json, max_revise_rounds, updated_at, scm_policy, auto_gate_on_done FROM review_policy WHERE id=1",
                    [],
                    |row| {
                        Ok(ReviewPolicyDto {
                            auto_gate_on_done: row.get::<_, Option<bool>>(5)?.unwrap_or(false),
                            mode: decode_enum(&row.get::<_, String>(0)?)?,
                            blind_seats: parse_json(row.get(1)?, 1)?,
                            max_revise_rounds: row.get(2)?,
                            updated_at: row.get(3)?,
                            scm_policy: row.get::<_, Option<String>>(4)?.map(|v| decode_enum(&v)).transpose()?.unwrap_or_default(),
                        })
                    },
                )
                .optional()?;
            Ok(policy.unwrap_or_else(|| ReviewPolicyDto {
                auto_gate_on_done: false,
                mode: ReviewMode::DailyHeterogeneous,
                scm_policy: ScmPolicy::default(),
                blind_seats: Vec::new(),
                max_revise_rounds: 3,
                updated_at: String::new(),
            }))
        })
    }

    /// Saves the review policy. Allows 0, 1, or up to 5 seats and 1..=10 revise rounds.
    pub fn set_review_policy(
        &self,
        mode: ReviewMode,
        blind_seats: Vec<RolePresetDto>,
        max_revise_rounds: u32,
        scm_policy: ScmPolicy,
    ) -> Result<ReviewPolicyDto> {
        self.set_review_policy_with_auto_gate(
            mode,
            blind_seats,
            max_revise_rounds,
            scm_policy,
            false,
        )
    }

    pub fn set_review_policy_with_auto_gate(
        &self,
        mode: ReviewMode,
        blind_seats: Vec<RolePresetDto>,
        max_revise_rounds: u32,
        scm_policy: ScmPolicy,
        auto_gate_on_done: bool,
    ) -> Result<ReviewPolicyDto> {
        if !(1..=10).contains(&max_revise_rounds) {
            return Err(Error::Invalid("max_revise_rounds must be between 1 and 10"));
        }
        if blind_seats.len() > 5 {
            return Err(Error::Invalid("at most 5 review seats are supported"));
        }
        self.write(move |db| {
            let updated_at = now(db)?;
            db.execute(
                "INSERT INTO review_policy(id, mode, blind_seats_json, max_revise_rounds, updated_at, scm_policy, auto_gate_on_done)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET mode=excluded.mode,
                    blind_seats_json=excluded.blind_seats_json,
                    max_revise_rounds=excluded.max_revise_rounds,
                    updated_at=excluded.updated_at, scm_policy=excluded.scm_policy,
                    auto_gate_on_done=excluded.auto_gate_on_done",
                params![
                    enum_value(mode)?,
                    serde_json::to_string(&blind_seats)?,
                    max_revise_rounds,
                    updated_at,
                    enum_value(scm_policy)?,
                    auto_gate_on_done
                ],
            )?;
            Ok(ReviewPolicyDto {
                auto_gate_on_done,
                mode,
                scm_policy,
                blind_seats,
                max_revise_rounds,
                updated_at,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Error, Store};
    use polyclave_proto::{
        AgentRole, ReasoningEffort, ReviewMode, RolePresetDto, ScmPolicy, Vendor,
    };
    use rusqlite::Connection;

    fn preset(role: AgentRole, vendor: Vendor) -> RolePresetDto {
        RolePresetDto {
            role,
            vendor,
            model: Some("fixture-model".into()),
            reasoning_effort: Some(ReasoningEffort::Xhigh),
            updated_at: String::new(),
        }
    }

    #[test]
    fn auto_gate_policy_round_trips_and_null_is_false() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger.db")).unwrap();
        assert!(!store.get_review_policy().unwrap().auto_gate_on_done);
        store
            .set_review_policy_with_auto_gate(ReviewMode::Off, vec![], 3, ScmPolicy::Strict, true)
            .unwrap();
        assert!(store.get_review_policy().unwrap().auto_gate_on_done);
        store
            .write(|db| {
                db.execute("UPDATE review_policy SET auto_gate_on_done=NULL", [])?;
                Ok(())
            })
            .unwrap();
        assert!(!store.get_review_policy().unwrap().auto_gate_on_done);
    }

    #[test]
    fn scm_policy_round_trips_and_null_defaults_to_single_account() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger.db")).unwrap();
        for policy in [
            ScmPolicy::SingleAccount,
            ScmPolicy::Strict,
            ScmPolicy::LocalOnly,
        ] {
            let saved = store
                .set_review_policy(ReviewMode::Off, vec![], 3, policy)
                .unwrap();
            assert_eq!(saved.scm_policy, policy);
            assert_eq!(store.get_review_policy().unwrap().scm_policy, policy);
        }
        store
            .write(|db| {
                db.execute("UPDATE review_policy SET scm_policy=NULL", [])?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            store.get_review_policy().unwrap().scm_policy,
            ScmPolicy::SingleAccount
        );
    }

    #[test]
    fn existing_v10_database_upgrades_and_reopens_with_saved_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        drop(Store::open(&path).unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "DROP TABLE IF EXISTS role_presets;
             DROP TABLE IF EXISTS review_policy; PRAGMA user_version=10;",
        )
        .unwrap();
        let version = || {
            db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
                .unwrap()
        };
        assert_eq!(version(), 10);

        let store = Store::open(&path).unwrap();
        let saved = store
            .upsert_role_preset(preset(AgentRole::Hub, Vendor::Codex))
            .unwrap();
        let policy = store
            .set_review_policy(
                ReviewMode::MilestoneCrossReview,
                Vec::new(),
                4,
                ScmPolicy::SingleAccount,
            )
            .unwrap();
        drop(store);

        let reopened = Store::open(&path).unwrap();
        assert_eq!(version(), 11);
        assert_eq!(reopened.get_role_presets().unwrap(), vec![saved]);
        assert_eq!(reopened.get_review_policy().unwrap(), policy);
    }

    #[test]
    fn role_presets_round_trip_replace_and_delete_by_role() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger.db")).unwrap();

        let mut worker = preset(AgentRole::Worker, Vendor::Codex);
        let saved = store.upsert_role_preset(worker.clone()).unwrap();
        assert!(!saved.updated_at.is_empty());
        worker.updated_at.clone_from(&saved.updated_at);
        assert_eq!(saved, worker);

        let reviewer = store
            .upsert_role_preset(preset(AgentRole::Reviewer, Vendor::Claude))
            .unwrap();
        worker.vendor = Vendor::Agy;
        worker.model = None;
        worker.reasoning_effort = None;
        let updated = store.upsert_role_preset(worker.clone()).unwrap();
        worker.updated_at.clone_from(&updated.updated_at);
        assert_eq!(updated, worker);
        let presets = store.get_role_presets().unwrap();
        assert_eq!(presets.len(), 2);
        assert!(presets.contains(&updated));
        assert!(presets.contains(&reviewer));

        store.delete_role_preset(AgentRole::Worker).unwrap();
        assert_eq!(store.get_role_presets().unwrap(), vec![reviewer]);
    }

    #[test]
    fn unconfigured_settings_return_safe_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger.db")).unwrap();

        assert!(store.get_role_presets().unwrap().is_empty());
        let policy = store.get_review_policy().unwrap();
        assert_eq!(policy.mode, ReviewMode::DailyHeterogeneous);
        assert!(policy.blind_seats.is_empty());
        assert_eq!(policy.max_revise_rounds, 3);
        assert!(policy.updated_at.is_empty());
    }

    #[test]
    fn review_policy_supports_off_single_seat_and_custom_max_revise_rounds() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger.db")).unwrap();
        let seats = vec![
            preset(AgentRole::CouncilSeat, Vendor::Claude),
            preset(AgentRole::CouncilSeat, Vendor::Codex),
        ];

        let saved = store
            .set_review_policy(
                ReviewMode::TokenSaverBlind,
                seats.clone(),
                5,
                ScmPolicy::SingleAccount,
            )
            .unwrap();
        assert_eq!(saved.mode, ReviewMode::TokenSaverBlind);
        assert_eq!(saved.blind_seats, seats);
        assert_eq!(saved.max_revise_rounds, 5);
        assert!(!saved.updated_at.is_empty());
        assert_eq!(store.get_review_policy().unwrap(), saved);

        // 1 seat is allowed for user-configured custom review.
        let single = store
            .set_review_policy(
                ReviewMode::MilestoneCrossReview,
                vec![seats[0].clone()],
                2,
                ScmPolicy::SingleAccount,
            )
            .unwrap();
        assert_eq!(single.blind_seats.len(), 1);
        assert_eq!(single.max_revise_rounds, 2);

        // Bounds checks: 0 or >10 rounds, or >5 seats are rejected.
        assert!(matches!(
            store.set_review_policy(ReviewMode::Off, Vec::new(), 0, ScmPolicy::SingleAccount),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            store.set_review_policy(ReviewMode::Off, Vec::new(), 11, ScmPolicy::SingleAccount),
            Err(Error::Invalid(_))
        ));
        let six_seats = vec![seats[0].clone(); 6];
        assert!(matches!(
            store.set_review_policy(
                ReviewMode::TokenSaverBlind,
                six_seats,
                3,
                ScmPolicy::SingleAccount
            ),
            Err(Error::Invalid(_))
        ));

        let off = store
            .set_review_policy(ReviewMode::Off, Vec::new(), 1, ScmPolicy::SingleAccount)
            .unwrap();
        assert_eq!(off.mode, ReviewMode::Off);
        assert!(off.blind_seats.is_empty());
        assert_eq!(off.max_revise_rounds, 1);
        assert_eq!(store.get_review_policy().unwrap(), off);
    }
}

#[cfg(test)]
mod provider_profile_upgrade_tests {
    use crate::Store;
    use rusqlite::Connection;

    #[test]
    fn legacy_v10_provider_profiles_upgrades_to_allow_agy_cli_and_dsh_cli() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy-v10.db");
        drop(Store::open(&path).unwrap());

        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute_batch(
            "CREATE TABLE provider_profiles_old (
                id              TEXT PRIMARY KEY,
                display_name    TEXT NOT NULL,
                kind            TEXT NOT NULL CHECK (kind IN ('openai_compat', 'anthropic_compat', 'codex_cli', 'claude_cli')),
                base_url        TEXT,
                keyring_account TEXT,
                models_json     TEXT NOT NULL,
                created_at      TEXT NOT NULL
             );
             DROP TABLE provider_profiles;
             ALTER TABLE provider_profiles_old RENAME TO provider_profiles;
             INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
               VALUES('builtin-hub','Hub','codex_cli','[]','now');
             INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
               VALUES('s1','Hub','hub','/tmp/repo','builtin-hub','default','now'); PRAGMA user_version=10;",
        )
        .unwrap();
        db.pragma_update(None, "foreign_keys", true).unwrap();
        drop(db);

        let reopened = Store::open(&path).unwrap();
        reopened
            .write(|db| {
                db.execute(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('builtin-agy','agy','agy_cli','[]','now'),
                           ('builtin-dsh','dsh','dsh_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                     VALUES('t1','s1','/tmp/repo','T','{}','explicit_user',4,'active','now','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-agy','W agy','worker','agy','/tmp/repo','builtin-agy','default','now'),
                           ('w-dsh','W dsh','worker','dsh','/tmp/repo','builtin-dsh','default','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('r-agy','t1','s1','w-agy','req-agy','/tmp/repo','agy','do','/tmp/m','main','000','pending','now','now'),
                           ('r-dsh','t1','s1','w-dsh','req-dsh','/tmp/repo','dsh','do','/tmp/m','main','000','pending','now','now')",
                    [],
                )?;
                let version: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
                assert_eq!(version, 11);
                Ok(())
            })
            .unwrap();
    }
}
