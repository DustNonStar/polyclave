//! SQLite is owned by this crate; mutation jobs are serialized on one writer.
mod attempts;
mod control_mode;
mod hidden_projects;
mod hub;
mod lead_wait;
pub mod maintenance;
mod memory;
pub mod mesh_limits;
mod project_checks;
mod project_delete;
mod publish;
pub mod remote_dispatch;
mod repo_scm;
pub mod role_presets;
pub mod run_telemetry;
mod scm_cursors;
pub mod test_results;
pub use control_mode::{ControlMode, ProjectControlState};
pub use hub::{
    ApiHistoryRow, HubCompletion, HubMessage, HubTurn, LeadMergeRunEvidence, LeadMergeSettlement,
    StopUnknownProcess, ThreadDelta, TicketBasis, TicketIntent, HOST_OBSERVATION_KIND,
};
pub use lead_wait::{LeadAck, LeadAnswer, LeadCheck, LeadItem, LeadSeen};
pub use project_checks::{
    check_display_command, suggest_project_checks, ProjectCheckEntry, ProjectCheckExecutor,
    ProjectCheckPolicy, RequiredHostChecks, PROJECT_CHECK_PLATFORMS,
};
pub use project_delete::{DeletedProject, LiveWork};
pub use publish::{insert_run_origin_snapshot, OriginSnapshot};
pub use repo_scm::{CiMode, RepoCiPolicy};
mod stage2;
pub mod stage3;
pub mod stage4;
mod writer;

pub use attempts::{parse_review_report_verdict, RunReportDetails};
pub use memory::{
    memory_digest, CandidateMemory, Curator, MemoryAction, MemoryApproval, MemoryFilter,
    StageRetroCandidate, StageRetroCategory, StageRetroDecision, StageRetroIntake,
    StageRetroOutcome, StageRetroReview, LESSON_DIGEST_LABEL,
};
use rusqlite::{Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
pub use stage2::{
    host_check_sandbox_available, ApprovalActor, CouncilCheckpoint, Delivery, GateActionWindow,
    GateSettlement, MergeBranchCleanupRecord, NewCouncil, NewJobBranchPrGate, NewPrGate,
    NewPrGateCheck, NewPrReview, NewProposal, PrGateTestCounts, ProjectBranchCleanupRecord,
    RunCleanupInfo, ScmCursor, SettlementStep, StageDispatchState, TicketReplay,
};
pub use stage4::local_embedding;
pub use test_results::{record_test_result, test_results_for_sha, NewTestResult, TestResultChange};
pub use writer::{Changes, Store};

pub const MAX_TICKET_RUNS: u32 = 20;
/// Default Worker turn stall limit in minutes (Decision S7-C08 revision).
pub const DEFAULT_STALL_LIMIT_MINUTES: u64 = 10;
/// Upper bound for the host stall limit setting (24 hours).
pub const MAX_STALL_LIMIT_MINUTES: u64 = 1440;
/// `events.event_kind` value for host stuck-command records.
pub const STUCK_COMMAND_EVENT_KIND: &str = "stuck_command";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("project has live work: {0:?}")]
    ProjectLiveWork(LiveWork),
    #[error("another project references this project")]
    ProjectReferenced,
    #[error("the execution slot is busy")]
    BusyError,
    #[error("state conflicts with the request")]
    ConflictError,
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Missing(String),
    #[error("message not found in this session")]
    TicketMessageNotFound,
    #[error("this message already has a ticket")]
    TicketMessageUsed,
    #[error("ticket budget is exhausted")]
    BudgetExceededError,
    #[error("mesh node is at its concurrency limit of {0} Runs")]
    ConcurrencyLimit(u32),
    #[error("entity not found")]
    NotFound,
    #[error("invalid request: {0}")]
    Invalid(&'static str),
    #[error("invalid request: {0}")]
    InvalidDetail(String),
    #[error("a host resource is closed")]
    Closed,
    #[error(
        "storage is read-only: SQLite writer stopped; verify outstanding writes before retrying"
    )]
    WriterUnavailable,
    #[error("invalid data serialization")]
    Serde(#[from] serde_json::Error),
    #[error("storage operation failed")]
    Sql(rusqlite::Error),
}

impl From<rusqlite::Error> for Error {
    fn from(value: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(code, name) = &value {
            if code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER
                && name.as_deref() == Some("project deletion fence")
            {
                return Self::ConflictError;
            }
            if code.extended_code == 2067 {
                let key = name.as_deref().unwrap_or_default();
                if key.contains("turns.session_id") || key.contains("turns.run_id") {
                    return Self::BusyError;
                }
                return Self::ConflictError;
            }
        }
        Self::Sql(value)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

impl Store {
    pub fn codex_service_tier(&self) -> Result<Option<String>> {
        self.read(|db| {
            Ok(db.query_row(
                "SELECT service_tier FROM host_codex_settings WHERE singleton=1",
                [],
                |row| row.get(0),
            )?)
        })
    }

    pub fn set_codex_service_tier(&self, tier: Option<&str>) -> Result<()> {
        if tier.is_some_and(|value| !polyclave_proto::CODEX_SERVICE_TIERS.contains(&value)) {
            return Err(Error::InvalidDetail(format!(
                "unsupported codex service tier; allowed: {}",
                polyclave_proto::CODEX_SERVICE_TIERS.join(", ")
            )));
        }
        let tier = tier.map(str::to_owned);
        self.write(move |db| {
            db.execute(
                "UPDATE host_codex_settings SET service_tier=?1 WHERE singleton=1",
                [tier],
            )?;
            Ok(())
        })
    }

    pub fn stall_limit_minutes(&self) -> Result<u64> {
        self.read(|db| {
            let minutes: i64 = db.query_row(
                "SELECT limit_minutes FROM host_stall_settings WHERE singleton=1",
                [],
                |row| row.get(0),
            )?;
            u64::try_from(minutes).map_err(|_| Error::Invalid("invalid stall limit in storage"))
        })
    }

    pub fn set_stall_limit_minutes(&self, minutes: u64) -> Result<u64> {
        if minutes > MAX_STALL_LIMIT_MINUTES {
            return Err(Error::InvalidDetail(format!(
                "stall_limit_minutes must be an integer between 0 and {MAX_STALL_LIMIT_MINUTES}"
            )));
        }
        let stored = i64::try_from(minutes).map_err(|_| Error::Invalid("invalid stall limit"))?;
        self.write(move |db| {
            db.execute(
                "UPDATE host_stall_settings SET limit_minutes=?1 WHERE singleton=1",
                [stored],
            )?;
            Ok(minutes)
        })
    }

    pub fn stuck_commands_for_run(
        &self,
        run_id: &str,
    ) -> Result<Vec<polyclave_proto::StuckCommandRecordDto>> {
        let run_id = run_id.to_owned();
        self.read(move |db| stuck_commands_for_run(db, &run_id))
    }

    pub fn run_events(&self, run_id: &str) -> Result<Vec<polyclave_proto::RunEventDto>> {
        let run_id = run_id.to_owned();
        self.read(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1)",
                [&run_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::NotFound);
            }
            let mut stmt = db.prepare(
                "SELECT e.id, e.turn_id, e.event_kind, e.payload_json, e.created_at
                 FROM events e
                 JOIN turns t ON t.id = e.turn_id
                 WHERE t.run_id = ?1
                 ORDER BY e.id ASC",
            )?;
            let rows = stmt
                .query_map([&run_id], |row| {
                    let raw: String = row.get(3)?;
                    let payload_json = serde_json::from_str::<serde_json::Value>(&raw)
                        .unwrap_or(serde_json::Value::String(raw));
                    Ok(polyclave_proto::RunEventDto {
                        id: row.get(0)?,
                        turn_id: row.get(1)?,
                        event_kind: row.get(2)?,
                        payload_json,
                        created_at: row.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }
}

pub fn stuck_commands_for_run(
    db: &Connection,
    run_id: &str,
) -> Result<Vec<polyclave_proto::StuckCommandRecordDto>> {
    let mut stmt = db.prepare(
        "SELECT e.payload_json, e.created_at
         FROM events e
         JOIN turns t ON t.id = e.turn_id
         WHERE t.run_id = ?1 AND e.event_kind = ?2
         ORDER BY e.id ASC",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![run_id, STUCK_COMMAND_EVENT_KIND], |row| {
            let payload: String = row.get(0)?;
            let created_at: String = row.get(1)?;
            let mut record: polyclave_proto::StuckCommandRecordDto = parse_json(payload, 0)?;
            if record.created_at.is_empty() {
                record.created_at = created_at;
            }
            Ok(record)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn now(db: &Connection) -> Result<String> {
    Ok(
        db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| {
            r.get(0)
        })?,
    )
}

pub fn enum_value<T: Serialize>(value: T) -> Result<String> {
    serde_json::to_value(value)?
        .as_str()
        .map(str::to_owned)
        .ok_or(Error::Invalid("enum must serialize as a string"))
}

pub fn decode_enum<T: DeserializeOwned>(value: &str) -> rusqlite::Result<T> {
    decode_json(serde_json::Value::String(value.to_owned()), 0)
}

pub fn decode_json<T: DeserializeOwned>(
    value: serde_json::Value,
    index: usize,
) -> rusqlite::Result<T> {
    serde_json::from_value(value).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub fn parse_json<T: DeserializeOwned>(value: String, index: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&value).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub fn reserve_ticket(db: &Connection, id: &str, repo: &str) -> Result<()> {
    let row: Option<(String, String, u32, u32)> = db
        .query_row(
            "SELECT status,repo_cwd,runs_used,max_runs FROM tickets WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((status, recorded_repo, used, maximum)) = row else {
        return Err(Error::NotFound);
    };
    if status != "active" || repo != recorded_repo {
        return Err(Error::ConflictError);
    }
    if used >= maximum {
        return Err(Error::BudgetExceededError);
    }
    db.execute("UPDATE tickets SET runs_used=runs_used+1 WHERE id=?1", [id])?;
    Ok(())
}

pub fn new_id(prefix: char) -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}{}", &id[..8])
}

/// Version of an already-open, managed copy for the host's private ledger.
/// Stream the file and persist only this digest, never a second plaintext copy.
#[doc(hidden)]
pub fn private_copy_digest(mut file: &std::fs::File) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&buf[..n]);
    }
}
