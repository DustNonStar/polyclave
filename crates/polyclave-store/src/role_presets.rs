use crate::{decode_enum, enum_value, now, parse_json, Error, Result, Store};
use polyclave_proto::{AgentRole, ReviewMode, ReviewPolicyDto, RolePresetDto};
use rusqlite::{params, Connection, OptionalExtension};

/// Adds settings tables to both new and existing v10 ledgers.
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
            updated_at TEXT NOT NULL
         );",
    )?;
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
                    "SELECT mode, blind_seats_json, updated_at FROM review_policy WHERE id=1",
                    [],
                    |row| {
                        Ok(ReviewPolicyDto {
                            mode: decode_enum(&row.get::<_, String>(0)?)?,
                            blind_seats: parse_json(row.get(1)?, 1)?,
                            updated_at: row.get(2)?,
                        })
                    },
                )
                .optional()?;
            Ok(policy.unwrap_or_else(|| ReviewPolicyDto {
                mode: ReviewMode::DailyHeterogeneous,
                blind_seats: Vec::new(),
                updated_at: String::new(),
            }))
        })
    }

    /// An empty seat list leaves heterogeneous fallback to the caller.
    /// Explicit blind review requires at least two seats. The caller checks
    /// heterogeneity against the Worker when applying the policy to a Run.
    pub fn set_review_policy(
        &self,
        mode: ReviewMode,
        blind_seats: Vec<RolePresetDto>,
    ) -> Result<ReviewPolicyDto> {
        if mode != ReviewMode::DailyHeterogeneous && blind_seats.len() == 1 {
            return Err(Error::Invalid(
                "blind review requires at least two explicit seats",
            ));
        }
        self.write(move |db| {
            let updated_at = now(db)?;
            db.execute(
                "INSERT INTO review_policy(id, mode, blind_seats_json, updated_at)
                 VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET mode=excluded.mode,
                    blind_seats_json=excluded.blind_seats_json, updated_at=excluded.updated_at",
                params![
                    enum_value(mode)?,
                    serde_json::to_string(&blind_seats)?,
                    updated_at
                ],
            )?;
            Ok(ReviewPolicyDto {
                mode,
                blind_seats,
                updated_at,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Error, Store};
    use polyclave_proto::{AgentRole, ReasoningEffort, ReviewMode, RolePresetDto, Vendor};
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
    fn existing_v10_database_upgrades_and_reopens_with_saved_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        drop(Store::open(&path).unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "DROP TABLE IF EXISTS role_presets;
             DROP TABLE IF EXISTS review_policy;",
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
            .set_review_policy(ReviewMode::MilestoneCrossReview, Vec::new())
            .unwrap();
        drop(store);

        let reopened = Store::open(&path).unwrap();
        assert_eq!(version(), 10);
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
        assert!(policy.updated_at.is_empty());
    }

    #[test]
    fn review_policy_replaces_its_mode_and_seats_and_rejects_a_single_blind_seat() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger.db")).unwrap();
        let seats = vec![
            preset(AgentRole::CouncilSeat, Vendor::Claude),
            preset(AgentRole::CouncilSeat, Vendor::Codex),
        ];

        let saved = store
            .set_review_policy(ReviewMode::TokenSaverBlind, seats.clone())
            .unwrap();
        assert_eq!(saved.mode, ReviewMode::TokenSaverBlind);
        assert_eq!(saved.blind_seats, seats);
        assert!(!saved.updated_at.is_empty());
        assert_eq!(store.get_review_policy().unwrap(), saved);

        assert!(matches!(
            store.set_review_policy(ReviewMode::MilestoneCrossReview, vec![seats[0].clone()]),
            Err(Error::Invalid(_))
        ));
        assert_eq!(store.get_review_policy().unwrap(), saved);

        let updated = store
            .set_review_policy(ReviewMode::MilestoneCrossReview, Vec::new())
            .unwrap();
        assert_eq!(updated.mode, ReviewMode::MilestoneCrossReview);
        assert!(updated.blind_seats.is_empty());
        assert_eq!(store.get_review_policy().unwrap(), updated);
    }
}
