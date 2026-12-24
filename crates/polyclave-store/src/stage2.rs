//! Stage 2 durable state: blind councils, PR gates, SCM observer cursors and
//! the global Pause flag. Every mutation runs on the single writer and appends
//! its public projection to `change_log` in the same transaction.
mod settlement;
use crate::{
    decode_enum, enum_value, new_id, now, parse_json, project_checks::load_project_checks, Error,
    Result, Store,
};
pub use settlement::{Delivery, GateSettlement, SettlementStep};

/// Adds `pr_gates.remote_intent` to a ledger written before it existed.
///
/// Additive and idempotent, checked against the live schema so `user_version`
/// stays 10. A `NULL` value means no unconfirmed remote operation.
pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    // A pre-binding council keeps its original repository/ticket scope. Never
    // infer who owned a historical meeting from today's sessions.
    if db.table_exists(None, "councils")? {
        for column in ["owner_hub_id", "execution_json"] {
            if !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('councils') WHERE name=?1)",
                [column],
                |r| r.get::<_, bool>(0),
            )? {
                db.execute_batch(&format!("ALTER TABLE councils ADD COLUMN {column} TEXT;"))?;
            }
        }
    }
    let present: Option<i64> = db
        .query_row(
            "SELECT 1 FROM pragma_table_info('pr_gates') WHERE name='remote_intent'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if present.is_none() {
        db.execute_batch(
            "ALTER TABLE pr_gates ADD COLUMN remote_intent TEXT
             CHECK (remote_intent IN ('enable', 'disable'));",
        )?;
    }
    let has_review_mode: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gates') WHERE name='review_mode')",
        [],
        |r| r.get(0),
    )?;
    if !has_review_mode {
        db.execute_batch("ALTER TABLE pr_gates ADD COLUMN review_mode TEXT;")?;
    }
    let has_coverage: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_reviews') WHERE name='coverage_json')",
        [],
        |r| r.get(0),
    )?;
    if !has_coverage {
        db.execute_batch("ALTER TABLE pr_reviews ADD COLUMN coverage_json TEXT;")?;
    }
    let has_scm_policy: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gates') WHERE name='scm_policy')",
        [],
        |r| r.get(0),
    )?;
    if !has_scm_policy {
        db.execute_batch("ALTER TABLE pr_gates ADD COLUMN scm_policy TEXT;")?;
    }
    let has_merger_login: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gates') WHERE name='merger_login')",
        [],
        |r| r.get(0),
    )?;
    if !has_merger_login {
        db.execute_batch("ALTER TABLE pr_gates ADD COLUMN merger_login TEXT;")?;
    }
    let has_merger_comment_sha: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gates') WHERE name='merger_comment_sha')",
        [],
        |r| r.get(0),
    )?;
    if !has_merger_comment_sha {
        db.execute_batch("ALTER TABLE pr_gates ADD COLUMN merger_comment_sha TEXT;")?;
    }
    let has_status_detail: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gates') WHERE name='status_detail')",
        [],
        |r| r.get(0),
    )?;
    if !has_status_detail {
        db.execute_batch("ALTER TABLE pr_gates ADD COLUMN status_detail TEXT;")?;
    }
    for column in [
        "escalation_report_json",
        "escalation_route_json",
        "job_branch",
        "base_branch",
        "approved_at",
        "merged_sha",
        "rejected_review_json",
        "approval_history_json",
        "merger_anomaly",
        "result_published_sha",
        "settlement_json",
        "failure_receipt_json",
        "combined_head_sha",
        "bound_tips_json",
    ] {
        let present: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gates') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )?;
        if !present {
            db.execute_batch(&format!("ALTER TABLE pr_gates ADD COLUMN {column} TEXT;"))?;
        }
    }
    let has_kind: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gates') WHERE name='kind')",
        [],
        |r| r.get(0),
    )?;
    if !has_kind {
        db.execute_batch(
            "ALTER TABLE pr_gates ADD COLUMN kind TEXT NOT NULL DEFAULT 'per_run' CHECK (kind IN ('per_run', 'job_branch'));",
        )?;
    }
    // New states were added to the status CHECK, most recently `awaiting_checks`.
    // SQLite cannot add a value to a CHECK, so the table is
    // rebuilt in place when the live schema does not know the newest one. The
    // columns above are added first, so the rebuild carries them. `user_version`
    // still stays 10.
    let accepts_state: bool = db.query_row(
        "SELECT instr(COALESCE((SELECT sql FROM sqlite_master WHERE type='table' AND name='pr_gates'),''),
                          'awaiting_checks') > 0",
        [],
        |r| r.get(0),
    )?;
    if !accepts_state {
        rebuild_pr_gates(db)?;
    }
    db.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS pr_gates_active_job_branch
           ON pr_gates(ticket_id, job_branch)
           WHERE kind = 'job_branch'
             AND job_branch IS NOT NULL
             AND (auto_merge_armed = 1
                  OR status IN ('pending', 'scope_violation', 'reviewing', 'revise_requested',
                                'awaiting_human_approval', 'awaiting_checks', 'awaiting_merger',
                                'approved', 'auto_merge_armed', 'paused'));
         CREATE TABLE IF NOT EXISTS pr_gate_checks (
           id          TEXT PRIMARY KEY,
           pr_gate_id  TEXT NOT NULL REFERENCES pr_gates(id),
           checked_sha TEXT NOT NULL,
           command     TEXT NOT NULL,
           exit_status INTEGER NOT NULL,
           output      TEXT NOT NULL,
           passed      INTEGER NOT NULL CHECK (passed IN (0, 1)),
           skipped     INTEGER NOT NULL DEFAULT 0 CHECK (skipped IN (0, 1)),
           status      TEXT NOT NULL DEFAULT 'finished' CHECK (status IN ('running', 'finished')),
           recorded_at TEXT NOT NULL,
           tests_passed  INTEGER,
           tests_failed  INTEGER,
           tests_ignored INTEGER
         );
         CREATE INDEX IF NOT EXISTS pr_gate_checks_by_gate ON pr_gate_checks(pr_gate_id, checked_sha);
         CREATE TABLE IF NOT EXISTS pr_gate_fix_commits (
           pr_gate_id  TEXT NOT NULL REFERENCES pr_gates(id),
           ticket_id   TEXT NOT NULL REFERENCES tickets(id),
           sha         TEXT NOT NULL,
           recorded_at TEXT NOT NULL,
           PRIMARY KEY (pr_gate_id, sha)
         );
         CREATE INDEX IF NOT EXISTS pr_gate_fix_commits_by_ticket ON pr_gate_fix_commits(ticket_id, sha);
         CREATE TABLE IF NOT EXISTS ticket_replay_commits (
           replay_sha    TEXT PRIMARY KEY,
           ticket_id     TEXT NOT NULL REFERENCES tickets(id),
           source_run_id TEXT NOT NULL REFERENCES runs(id),
           source_sha    TEXT NOT NULL,
           base_sha      TEXT NOT NULL,
           recorded_at   TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS ticket_replay_commits_by_ticket ON ticket_replay_commits(ticket_id);
         CREATE TABLE IF NOT EXISTS project_settings (
           repo_cwd                       TEXT PRIMARY KEY,
           job_branch_host_checks_enabled INTEGER NOT NULL DEFAULT 0 CHECK (job_branch_host_checks_enabled IN (0, 1)),
           updated_at                     TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS project_branch_cleanups (
           repo_cwd    TEXT PRIMARY KEY,
           ran_at      TEXT NOT NULL,
           report_json TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS merge_branch_cleanups (
           gate_id     TEXT PRIMARY KEY,
           repo_cwd    TEXT NOT NULL,
           ran_at      TEXT NOT NULL,
           report_json TEXT NOT NULL
         );",
    )?;
    db.execute_batch(STAGE_DISPATCH_SCHEMA)?;
    crate::project_checks::upgrade(db)?;
    let has_check_status: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gate_checks') WHERE name='status')",
        [],
        |r| r.get(0),
    )?;
    if !has_check_status {
        db.execute_batch(
            "ALTER TABLE pr_gate_checks ADD COLUMN status TEXT NOT NULL DEFAULT 'finished' CHECK (status IN ('running', 'finished'));",
        )?;
    }
    let has_check_skipped: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gate_checks') WHERE name='skipped')",
        [],
        |r| r.get(0),
    )?;
    if !has_check_skipped {
        db.execute_batch(
            "ALTER TABLE pr_gate_checks ADD COLUMN skipped INTEGER NOT NULL DEFAULT 0 CHECK (skipped IN (0, 1));",
        )?;
    }
    // Nullable without a default: unknown counts must never read as zero.
    for column in ["tests_passed", "tests_failed", "tests_ignored"] {
        let has_column: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pr_gate_checks') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )?;
        if !has_column {
            db.execute_batch(&format!(
                "ALTER TABLE pr_gate_checks ADD COLUMN {column} INTEGER;"
            ))?;
        }
    }
    Ok(())
}

/// Rebuilds `pr_gates` with the new status CHECK, keeping every row.
///
/// Leave the reviews, checks and fix commits in place. Defer their NO ACTION
/// references until the migration commits, inserting the parents under their
/// final name (renaming a populated replacement does not settle deferred FKs).
// Any later rebuild must carry every column (review_mode, scm_policy, merger_login):
// losing review_mode silently returns review-off gates to arming.
fn rebuild_pr_gates(db: &Connection) -> Result<()> {
    if db.is_autocommit() {
        return Err(Error::Invalid("gate rebuild needs a migration transaction"));
    }
    // A mixed-version restore must not turn a rebuild into a cascading
    // deletion: SQLite executes FK actions even when checks are deferred.
    let destructive_action: bool = db.query_row(
        r#"SELECT EXISTS(SELECT 1 FROM sqlite_master m, pragma_foreign_key_list(m.name) fk
            WHERE m.type='table' AND fk."table"='pr_gates' COLLATE NOCASE
              AND fk.on_delete NOT IN ('NO ACTION','RESTRICT'))"#,
        [],
        |row| row.get(0),
    )?;
    if destructive_action {
        return Err(Error::Invalid("unsafe PR gate evidence migration"));
    }
    db.execute_batch(
        "PRAGMA defer_foreign_keys = ON;
         CREATE TEMP TABLE pr_gates_parked AS SELECT * FROM pr_gates;
         DROP TABLE pr_gates;
         CREATE TABLE pr_gates (
           id                    TEXT PRIMARY KEY,
           run_id                TEXT NOT NULL REFERENCES runs(id),
           ticket_id             TEXT NOT NULL REFERENCES tickets(id),
           kind                  TEXT NOT NULL DEFAULT 'per_run' CHECK (kind IN ('per_run', 'job_branch')),
           job_branch            TEXT,
           repo_slug             TEXT NOT NULL,
           branch                TEXT NOT NULL,
           base_sha              TEXT NOT NULL,
           head_sha              TEXT NOT NULL,
           pr_number             INTEGER,
           pr_url                TEXT,
           status                TEXT NOT NULL CHECK (status IN ('pending', 'scope_violation', 'reviewing', 'revise_requested',
                                   'awaiting_human_approval', 'awaiting_checks', 'awaiting_merger', 'approved', 'auto_merge_armed', 'merged', 'escalated', 'paused', 'failed')),
           touched_paths_json    TEXT NOT NULL DEFAULT '[]',
           scope_violations_json TEXT NOT NULL DEFAULT '[]',
           revise_rounds         INTEGER NOT NULL DEFAULT 0 CHECK (revise_rounds >= 0),
           auto_merge_armed      INTEGER NOT NULL DEFAULT 0 CHECK (auto_merge_armed IN (0, 1)),
           remote_intent         TEXT CHECK (remote_intent IN ('enable', 'disable')),
           created_at            TEXT NOT NULL,
           updated_at            TEXT NOT NULL,
           review_mode           TEXT,
           scm_policy            TEXT,
           merger_login          TEXT,
           merger_comment_sha    TEXT,
           result_published_sha  TEXT,
           status_detail         TEXT,
           escalation_report_json TEXT,
           escalation_route_json TEXT,
           base_branch           TEXT,
           approved_at           TEXT,
           merged_sha            TEXT,
           rejected_review_json  TEXT,
           approval_history_json TEXT,
           merger_anomaly        TEXT,
           settlement_json       TEXT,
           failure_receipt_json  TEXT,
           combined_head_sha     TEXT,
           bound_tips_json       TEXT);
         INSERT INTO pr_gates(id,run_id,ticket_id,kind,job_branch,repo_slug,branch,base_sha,head_sha,pr_number,pr_url,status,
                  touched_paths_json,scope_violations_json,revise_rounds,auto_merge_armed,remote_intent,
                  created_at,updated_at,review_mode,scm_policy,merger_login,merger_comment_sha,result_published_sha,status_detail,escalation_report_json,escalation_route_json,
                  base_branch,approved_at,merged_sha,rejected_review_json,approval_history_json,merger_anomaly,settlement_json,
                  failure_receipt_json,combined_head_sha,bound_tips_json)
           SELECT id,run_id,ticket_id,kind,job_branch,repo_slug,branch,base_sha,head_sha,pr_number,pr_url,status,
                  touched_paths_json,scope_violations_json,revise_rounds,auto_merge_armed,remote_intent,
                  created_at,updated_at,review_mode,scm_policy,merger_login,merger_comment_sha,result_published_sha,status_detail,escalation_report_json,escalation_route_json,
                  base_branch,approved_at,merged_sha,rejected_review_json,approval_history_json,merger_anomaly,settlement_json,
                  failure_receipt_json,combined_head_sha,bound_tips_json
           FROM pr_gates_parked;
         DROP TABLE pr_gates_parked;
         CREATE INDEX IF NOT EXISTS pr_gates_armed ON pr_gates(auto_merge_armed) WHERE auto_merge_armed = 1;",
    )?;
    // Commit checks new violations only. Reject an incomplete restored ledger
    // without discarding orphaned evidence or committing a partial upgrade.
    let broken: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master m, pragma_foreign_key_check(m.name)
            WHERE m.type='table' AND m.name IN ('pr_gates','pr_reviews','pr_gate_checks','pr_gate_fix_commits'))",
        [],
        |row| row.get(0),
    )?;
    if broken {
        return Err(Error::Invalid(
            "incomplete PR gate evidence during migration",
        ));
    }
    Ok(())
}
use polyclave_proto::{
    delivery_receipt::{FailureCategory, ProtectedActionTier, StructuredFailureReceipt},
    ChangeTopic, CouncilDto, CouncilLevel, CouncilProposalDto, CouncilStatus, EscalationReport,
    PauseStateDto, PlanningPreference, PrGateCheckDto, PrGateDto, PrGateStatus, PrReviewDto,
    ProposalPayload, ReviewCoverageDto, ReviewVerdict, RouteTarget, Vendor,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

/// The audit record of one host replay: `replay_sha` is the new head after the
/// verified `source_sha` of `source_run_id` was applied on top of `base_sha`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct TicketReplay {
    pub ticket_id: String,
    pub source_run_id: String,
    pub source_sha: String,
    pub base_sha: String,
    pub replay_sha: String,
    pub recorded_at: String,
}

/// Only the authentication middleware identifies a client. The shared
/// loopback credential identifies neither a particular person nor a model.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ApprovalActor {
    LocalClient,
    Device(String),
    HostAuto,
    Internal,
}

impl ApprovalActor {
    pub fn required_status(&self) -> PrGateStatus {
        match self {
            Self::HostAuto => PrGateStatus::AwaitingChecks,
            _ => PrGateStatus::AwaitingHumanApproval,
        }
    }
}

enum ApprovalEffect {
    Remote,
    /// Carries the settlement journal, so that it is written with the receipt.
    Publish(Box<GateSettlement>),
    Merge {
        sha: String,
        detail: String,
    },
}

pub fn host_check_sandbox_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        static PROBE: CachedSandboxProbe = CachedSandboxProbe::new();
        PROBE.get_or_probe(|| {
            probe_sandbox_exec_outcome(std::path::Path::new("/usr/bin/sandbox-exec"))
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(any(target_os = "macos", test))]
struct CachedSandboxProbe {
    cached: std::sync::OnceLock<bool>,
    init_lock: std::sync::Mutex<()>,
}

#[cfg(any(target_os = "macos", test))]
impl CachedSandboxProbe {
    const fn new() -> Self {
        Self {
            cached: std::sync::OnceLock::new(),
            init_lock: std::sync::Mutex::new(()),
        }
    }

    fn get_or_probe(&self, probe: impl FnOnce() -> Option<bool>) -> bool {
        if let Some(&available) = self.cached.get() {
            return available;
        }
        let _guard = self.init_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&available) = self.cached.get() {
            return available;
        }
        match probe() {
            Some(definitive) => {
                let _ = self.cached.set(definitive);
                definitive
            }
            None => false,
        }
    }
}

/// Returns `Some(true)` when `sandbox_exec` exits 0, `Some(false)` for a
/// definitive failure (non-zero exit or `NotFound`), and `None` for a transient
/// spawn error that should not be cached.
#[cfg(any(target_os = "macos", test))]
fn probe_sandbox_exec_outcome(sandbox_exec: &std::path::Path) -> Option<bool> {
    use std::process::{Command, Stdio};
    match Command::new(sandbox_exec)
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) => Some(status.success()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

#[cfg(test)]
fn probe_sandbox_exec(sandbox_exec: &std::path::Path) -> bool {
    probe_sandbox_exec_outcome(sandbox_exec).unwrap_or(false)
}

/// Additive, idempotent Stage 2 schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS councils (
  id                      TEXT PRIMARY KEY,
  ticket_id               TEXT REFERENCES tickets(id),
  repo_cwd                TEXT NOT NULL,
  level                   TEXT NOT NULL CHECK (level IN ('direction', 'detail')),
  status                  TEXT NOT NULL CHECK (status IN ('running', 'awaiting_user', 'decided', 'cancelled', 'failed')),
  prompt                  TEXT NOT NULL,
  preference              TEXT NOT NULL CHECK (preference IN ('thorough', 'balanced', 'conservative')),
  escalation_reasons_json TEXT NOT NULL DEFAULT '[]',
  chosen_label            TEXT,
  decision_note           TEXT,
  created_at              TEXT NOT NULL,
  decided_at              TEXT,
  CHECK ((status = 'decided') = (chosen_label IS NOT NULL AND decided_at IS NOT NULL))
);
CREATE TABLE IF NOT EXISTS council_proposals (
  id            TEXT PRIMARY KEY,
  council_id    TEXT NOT NULL REFERENCES councils(id),
  label         TEXT NOT NULL,
  vendor        TEXT NOT NULL CHECK (vendor IN ('codex', 'claude', 'agy', 'dsh', 'mcode')),
  model         TEXT NOT NULL,
  payload_json  TEXT NOT NULL,
  input_hash    TEXT NOT NULL,
  created_at    TEXT NOT NULL,
  UNIQUE (council_id, label)
);
CREATE TABLE IF NOT EXISTS council_checkpoints (
  council_id    TEXT NOT NULL REFERENCES councils(id),
  step_key      TEXT NOT NULL,
  input_hash    TEXT NOT NULL,
  output_json   TEXT NOT NULL,
  created_at    TEXT NOT NULL,
  PRIMARY KEY (council_id, step_key)
);
CREATE TABLE IF NOT EXISTS pr_gates (
  id                    TEXT PRIMARY KEY,
  run_id                TEXT NOT NULL REFERENCES runs(id),
  ticket_id             TEXT NOT NULL REFERENCES tickets(id),
  kind                  TEXT NOT NULL DEFAULT 'per_run' CHECK (kind IN ('per_run', 'job_branch')),
  job_branch            TEXT,
  repo_slug             TEXT NOT NULL,
  branch                TEXT NOT NULL,
  base_sha              TEXT NOT NULL,
  head_sha              TEXT NOT NULL,
  pr_number             INTEGER,
  pr_url                TEXT,
  status                TEXT NOT NULL CHECK (status IN ('pending', 'scope_violation', 'reviewing', 'revise_requested',
                          'awaiting_human_approval', 'awaiting_checks', 'awaiting_merger', 'approved', 'auto_merge_armed', 'merged', 'escalated', 'paused', 'failed')),
  status_detail         TEXT,
  touched_paths_json    TEXT NOT NULL DEFAULT '[]',
  scope_violations_json TEXT NOT NULL DEFAULT '[]',
  revise_rounds         INTEGER NOT NULL DEFAULT 0 CHECK (revise_rounds >= 0),
  auto_merge_armed      INTEGER NOT NULL DEFAULT 0 CHECK (auto_merge_armed IN (0, 1)),
  remote_intent         TEXT CHECK (remote_intent IN ('enable', 'disable')),
  created_at            TEXT NOT NULL,
  updated_at            TEXT NOT NULL,
  failure_receipt_json  TEXT,
  combined_head_sha     TEXT,
  bound_tips_json       TEXT
);
CREATE INDEX IF NOT EXISTS pr_gates_armed ON pr_gates(auto_merge_armed) WHERE auto_merge_armed = 1;
CREATE TABLE IF NOT EXISTS pr_reviews (
  id                TEXT PRIMARY KEY,
  pr_gate_id        TEXT NOT NULL REFERENCES pr_gates(id),
  reviewer_vendor   TEXT NOT NULL CHECK (reviewer_vendor IN ('codex', 'claude', 'agy', 'dsh', 'mcode')),
  reviewer_model    TEXT NOT NULL,
  reviewed_sha      TEXT NOT NULL,
  verdict           TEXT NOT NULL CHECK (verdict IN ('approve', 'revise')),
  comments          TEXT NOT NULL,
  github_review_id  INTEGER,
  created_at        TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS pr_gate_checks (
  id          TEXT PRIMARY KEY,
  pr_gate_id  TEXT NOT NULL REFERENCES pr_gates(id),
  checked_sha TEXT NOT NULL,
  command     TEXT NOT NULL,
  exit_status INTEGER NOT NULL,
  output      TEXT NOT NULL,
  passed      INTEGER NOT NULL CHECK (passed IN (0, 1)),
  skipped     INTEGER NOT NULL DEFAULT 0 CHECK (skipped IN (0, 1)),
  status      TEXT NOT NULL DEFAULT 'finished' CHECK (status IN ('running', 'finished')),
  recorded_at TEXT NOT NULL,
  tests_passed  INTEGER,
  tests_failed  INTEGER,
  tests_ignored INTEGER
);
CREATE INDEX IF NOT EXISTS pr_gate_checks_by_gate ON pr_gate_checks(pr_gate_id, checked_sha);
CREATE TABLE IF NOT EXISTS scm_observer_cursors (
  repo_slug        TEXT NOT NULL,
  pr_number        INTEGER NOT NULL,
  last_event_etag  TEXT,
  last_check_sha   TEXT,
  last_comment_id  INTEGER,
  updated_at       TEXT NOT NULL,
  PRIMARY KEY (repo_slug, pr_number)
);
CREATE TABLE IF NOT EXISTS host_pause_state (
  singleton   INTEGER PRIMARY KEY CHECK (singleton = 1),
  paused      INTEGER NOT NULL CHECK (paused IN (0, 1)),
  reason      TEXT,
  updated_at  TEXT NOT NULL
);
INSERT OR IGNORE INTO host_pause_state(singleton,paused,reason,updated_at)
  VALUES(1,0,NULL,strftime('%Y-%m-%dT%H:%M:%fZ','now'));
CREATE TABLE IF NOT EXISTS project_branch_cleanups (
  repo_cwd    TEXT PRIMARY KEY,
  ran_at      TEXT NOT NULL,
  report_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS merge_branch_cleanups (
  gate_id     TEXT PRIMARY KEY,
  repo_cwd    TEXT NOT NULL,
  ran_at      TEXT NOT NULL,
  report_json TEXT NOT NULL
);
";

pub struct NewCouncil {
    pub ticket_id: Option<String>,
    pub repo_cwd: String,
    pub level: CouncilLevel,
    pub preference: PlanningPreference,
    pub prompt: String,
}

/// Host-recorded attribution for one proposal. `vendor`/`model` come from the
/// host launch record and are never exposed until the council is decided.
pub struct NewProposal {
    pub label: String,
    pub vendor: Vendor,
    pub model: String,
    pub payload: ProposalPayload,
    pub input_hash: String,
}

pub struct NewPrGate {
    pub run_id: String,
    pub repo_slug: String,
    pub branch: String,
    pub base_sha: String,
    pub head_sha: String,
    pub touched_paths: Vec<String>,
}

pub struct NewJobBranchPrGate {
    pub run_id: String,
    pub ticket_id: String,
    pub repo_slug: String,
    pub job_branch: String,
    pub base_branch: String,
    pub base_sha: String,
    pub head_sha: String,
    pub touched_paths: Vec<String>,
}

pub struct NewPrGateCheck {
    pub checked_sha: String,
    pub command: String,
    pub exit_status: i32,
    pub output: String,
    pub passed: bool,
    pub skipped: bool,
}

/// Test counts parsed from a check's summary lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrGateTestCounts {
    pub passed: u32,
    pub failed: u32,
    pub ignored: u32,
}

pub struct NewPrReview {
    pub coverage: Option<ReviewCoverageDto>,
    pub reviewer_vendor: Vendor,
    pub reviewer_model: String,
    pub reviewed_sha: String,
    pub verdict: ReviewVerdict,
    pub comments: String,
    pub github_review_id: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScmCursor {
    pub repo_slug: String,
    pub pr_number: u32,
    pub last_event_etag: Option<String>,
    pub last_check_sha: Option<String>,
    pub last_comment_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CouncilCheckpoint {
    pub input_hash: String,
    pub output: Value,
}

fn ensure(cond: bool, message: &'static str) -> Result<()> {
    if cond {
        Ok(())
    } else {
        Err(Error::Invalid(message))
    }
}

// The single-repo ledger has exactly one Hub per project (schema v11).
// A repo-only desktop request has no session credential; still verify the
// stored Hub and Ticket against the live project, never just the ticket ID.
fn council_owner(
    db: &Connection,
    repo: &str,
    hub: Option<&str>,
    ticket: Option<&str>,
) -> Result<Option<String>> {
    let owner: Option<String> = db
        .query_row(
            "SELECT id FROM sessions WHERE role='hub' AND repo_cwd=?1",
            [repo],
            |r| r.get(0),
        )
        .optional()?;
    if hub.is_some() && hub != owner.as_deref() {
        return Err(Error::NotFound);
    }
    if let Some(ticket) = ticket {
        let owned: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM tickets WHERE id=?1 AND repo_cwd=?2 AND hub_session_id=?3)",
            params![ticket, repo, owner],
            |r| r.get(0),
        )?;
        if !owned {
            return Err(Error::NotFound);
        }
    }
    Ok(owner)
}

fn load_council(db: &Connection, id: &str) -> Result<CouncilDto> {
    let row = db
        .query_row(
            "SELECT id,ticket_id,repo_cwd,level,status,prompt,escalation_reasons_json,chosen_label,
                    decision_note,created_at,decided_at FROM councils WHERE id=?1",
            [id],
            |r| {
                Ok(CouncilDto {
                    id: r.get(0)?,
                    ticket_id: r.get(1)?,
                    repo_cwd: r.get(2)?,
                    level: decode_enum(&r.get::<_, String>(3)?)?,
                    status: decode_enum(&r.get::<_, String>(4)?)?,
                    prompt: r.get(5)?,
                    escalation_reasons: parse_json(r.get(6)?, 6)?,
                    chosen_label: r.get(7)?,
                    decision_note: r.get(8)?,
                    proposals: Vec::new(),
                    created_at: r.get(9)?,
                    decided_at: r.get(10)?,
                })
            },
        )
        .optional()?;
    let Some(mut council) = row else {
        return Err(Error::NotFound);
    };
    // Blind projection: attribution is stripped here, in Rust, unless decided.
    let reveal = council.status == CouncilStatus::Decided;
    let mut stmt = db.prepare(
        "SELECT label,payload_json,vendor,model FROM council_proposals
         WHERE council_id=?1 ORDER BY rowid",
    )?;
    let mut rows = stmt.query([id])?;
    while let Some(r) = rows.next()? {
        council.proposals.push(CouncilProposalDto {
            label: r.get(0)?,
            payload: parse_json(r.get(1)?, 1)?,
            vendor: if reveal {
                Some(decode_enum(&r.get::<_, String>(2)?)?)
            } else {
                None
            },
            model: if reveal { Some(r.get(3)?) } else { None },
        });
    }
    Ok(council)
}

fn publish_council(db: &Connection, id: &str) -> Result<CouncilDto> {
    let council = load_council(db, id)?;
    Store::append_change(
        db,
        ChangeTopic::Council,
        id,
        &serde_json::to_value(&council)?,
    )?;
    Ok(council)
}

fn council_status(db: &Connection, id: &str) -> Result<CouncilStatus> {
    let status: Option<String> = db
        .query_row("SELECT status FROM councils WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(decode_enum(&status.ok_or(Error::NotFound)?)?)
}

fn open_council(status: CouncilStatus) -> bool {
    matches!(status, CouncilStatus::Running | CouncilStatus::AwaitingUser)
}

fn load_pr_gate(db: &Connection, id: &str) -> Result<PrGateDto> {
    let row = db
        .query_row(
            "SELECT id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,pr_number,pr_url,status,
                    scope_violations_json,revise_rounds,auto_merge_armed,updated_at,review_mode,scm_policy,merger_login,status_detail,escalation_report_json,escalation_route_json,
                    kind,job_branch,base_branch,approved_at,merged_sha
             FROM pr_gates WHERE id=?1",
            [id],
            |r| {
                Ok(PrGateDto {
                    id: r.get(0)?,
                    run_id: r.get(1)?,
                    ticket_id: r.get(2)?,
                    kind: decode_enum(&r.get::<_, String>(20)?)?,
                    job_branch: r.get(21)?,
                    base_branch: r.get(22)?,
                    repo_slug: r.get(3)?,
                    branch: r.get(4)?,
                    base_sha: r.get(5)?,
                    head_sha: r.get(6)?,
                    pr_number: r.get(7)?,
                    pr_url: r.get(8)?,
                    status: decode_enum(&r.get::<_, String>(9)?)?,
                    status_detail: r.get(17)?,
                    scope_violations: parse_json(r.get(10)?, 10)?,
                    revise_rounds: r.get(11)?,
                    auto_merge_armed: r.get(12)?,
                    scm_policy: r.get::<_, Option<String>>(15)?.map(|v| decode_enum(&v)).transpose()?,
                    merger_login: r.get(16)?,
                    escalation_report: r.get::<_, Option<String>>(18)?.map(|v| parse_json(v, 18)).transpose()?,
                    escalation_route: r.get::<_, Option<String>>(19)?.map(|v| parse_json(v, 19)).transpose()?,
                    reviews: Vec::new(),
                    host_checks: Vec::new(),
                    approved_at: r.get(23)?,
                    merged_sha: r.get(24)?,
                    updated_at: r.get(13)?,
                    review_mode: r
                        .get::<_, Option<String>>(14)?
                        .map(|mode| decode_enum(&mode))
                        .transpose()?,
                })
            },
        )
        .optional()?;
    let Some(mut gate) = row else {
        return Err(Error::NotFound);
    };
    let mut stmt = db.prepare(
        "SELECT id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,
                github_review_id,created_at,coverage_json FROM pr_reviews WHERE pr_gate_id=?1 ORDER BY rowid",
    )?;
    let mut rows = stmt.query([id])?;
    while let Some(r) = rows.next()? {
        gate.reviews.push(PrReviewDto {
            id: r.get(0)?,
            pr_gate_id: r.get(1)?,
            reviewer_vendor: decode_enum(&r.get::<_, String>(2)?)?,
            reviewer_model: r.get(3)?,
            reviewed_sha: r.get(4)?,
            verdict: decode_enum(&r.get::<_, String>(5)?)?,
            comments: r.get(6)?,
            github_review_id: r.get(7)?,
            created_at: r.get(8)?,
            coverage: r
                .get::<_, Option<String>>(9)?
                .map(|v| parse_json(v, 9))
                .transpose()?,
        });
    }
    let mut check_stmt = db.prepare(
        "SELECT command,exit_status,output,passed,skipped,checked_sha,recorded_at,status
         FROM pr_gate_checks WHERE pr_gate_id=?1 ORDER BY rowid",
    )?;
    let mut check_rows = check_stmt.query([id])?;
    while let Some(r) = check_rows.next()? {
        let finished = r.get::<_, String>(7)? == "finished";
        gate.host_checks.push(PrGateCheckDto {
            command: r.get(0)?,
            exit_status: r.get(1)?,
            output: r.get(2)?,
            passed: finished && r.get::<_, i64>(3)? != 0,
            skipped: finished && r.get::<_, i64>(4)? != 0,
            checked_sha: r.get(5)?,
            recorded_at: r.get(6)?,
        });
    }
    Ok(gate)
}

fn publish_pr_gate(db: &Connection, id: &str) -> Result<PrGateDto> {
    db.execute(
        "UPDATE pr_gates SET updated_at=?2 WHERE id=?1",
        params![id, now(db)?],
    )?;
    let gate = load_pr_gate(db, id)?;
    Store::append_change(db, ChangeTopic::PrGate, id, &serde_json::to_value(&gate)?)?;
    Ok(gate)
}

fn terminal_gate(status: PrGateStatus) -> bool {
    matches!(
        status,
        PrGateStatus::Merged | PrGateStatus::Failed | PrGateStatus::Escalated
    )
}

/// The only generic transition that resolves an outstanding remote intent is
/// a confirmed merge. Every other transition off the armed state is explicit.
/// An escalation without a receipt drops an older one: it names another reason.
fn write_gate_status(db: &Connection, id: &str, status: PrGateStatus) -> Result<PrGateDto> {
    db.execute(
        "UPDATE pr_gates SET status=?2,
           status_detail=CASE WHEN ?2='failed' THEN status_detail ELSE NULL END,
           failure_receipt_json=CASE WHEN ?2='escalated' THEN NULL ELSE failure_receipt_json END,
           auto_merge_armed=CASE WHEN ?2='merged' THEN 0 ELSE auto_merge_armed END,
           remote_intent=CASE WHEN ?2='merged' THEN NULL ELSE remote_intent END WHERE id=?1",
        params![id, enum_value(status)?],
    )?;
    publish_pr_gate(db, id)
}

fn gate_state(db: &Connection, id: &str) -> Result<(PrGateStatus, bool, String)> {
    let row: Option<(String, bool, String)> = db
        .query_row(
            "SELECT status,auto_merge_armed,head_sha FROM pr_gates WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (status, armed, head) = row.ok_or(Error::NotFound)?;
    Ok((decode_enum(&status)?, armed, head))
}

/// The changed paths of the reviewed range `gate.base_sha..head`. `None` when no
/// complete coverage of exactly that range is recorded.
fn reviewed_paths(gate: &PrGateDto, head: &str) -> Option<Vec<String>> {
    let coverage = gate
        .reviews
        .iter()
        .filter(|review| review.reviewed_sha == head)
        .filter_map(|review| review.coverage.as_ref())
        .find(|coverage| coverage.base_sha == gate.base_sha && coverage.head_sha == head)?;
    let mut paths: Vec<String> = coverage.excluded.iter().map(|f| f.path.clone()).collect();
    for file in coverage.chunks.iter().flat_map(|chunk| &chunk.files) {
        // A split file is listed as `path (part n/m)`. Both readings count, so
        // a file that is really named like that still matches its trigger.
        if let Some((path, _)) = file.rsplit_once(" (part ") {
            paths.push(path.to_owned());
        }
        paths.push(file.clone());
    }
    Some(paths)
}

/// Why the project's registered checks did not all pass on `head`. `None` when
/// they did, or when the project never registered a list.
fn registered_checks_gap(db: &Connection, gate: &PrGateDto, head: &str) -> Result<Option<String>> {
    let repo: String = db.query_row(
        "SELECT repo_cwd FROM runs WHERE id=?1",
        [&gate.run_id],
        |r| r.get(0),
    )?;
    let policy = match load_project_checks(db, &repo) {
        Ok(None) => return Ok(None),
        Ok(Some(policy)) => policy,
        // A damaged list must never read as "nothing registered".
        Err(_) => {
            return Ok(Some(
                "The project's check list could not be read, so the combined commit has no complete host checks"
                    .into(),
            ))
        }
    };
    let touched = reviewed_paths(gate, head);
    let required = policy.required_host_checks(touched.as_deref(), std::env::consts::OS);
    let missing: Vec<&str> = required
        .here
        .iter()
        .filter(|check| {
            let command = check.display_command();
            !gate.host_checks.iter().any(|done| {
                done.checked_sha == head && done.command == command && done.passed && !done.skipped
            })
        })
        // This host cannot produce the evidence, so it stays missing.
        .chain(&required.elsewhere)
        .map(|check| check.id.as_str())
        .collect();
    Ok((!missing.is_empty()).then(|| {
        format!(
            "Registered host checks did not run or pass on the combined commit: {}",
            missing.join(", ")
        )
    }))
}

/// Why the evidence on `gate` does not cover the combined commit it is bound to.
/// `None` when it does, or when the gate is not bound to a combination.
fn combined_evidence_gap(
    db: &Connection,
    gate: &PrGateDto,
) -> Result<Option<StructuredFailureReceipt>> {
    let combined: Option<String> = db.query_row(
        "SELECT combined_head_sha FROM pr_gates WHERE id=?1",
        [&gate.id],
        |r| r.get(0),
    )?;
    let Some(combined) = combined else {
        return Ok(None);
    };
    let reviews = || gate.reviews.iter().filter(|r| r.reviewed_sha == combined);
    let checks = || {
        gate.host_checks
            .iter()
            .filter(|c| c.checked_sha == combined)
    };
    let (category, summary) = if gate.head_sha != combined {
        (
            FailureCategory::PolicyRefused,
            "The gate's candidate is not the verified combined commit".to_owned(),
        )
    } else if !gate.scope_violations.is_empty() {
        (
            FailureCategory::ScopeViolation,
            "The combined commit has unresolved scope violations".to_owned(),
        )
    } else if reviews().next().is_none() || reviews().any(|r| r.verdict != ReviewVerdict::Approve) {
        (
            FailureCategory::ReviewBlocked,
            "The combined commit has no complete approving review".to_owned(),
        )
    // An unfinished check counts as not passed. A skipped one proves nothing.
    } else if checks().any(|c| !c.passed) || !checks().any(|c| c.passed && !c.skipped) {
        (
            FailureCategory::HostCheckFailed,
            "The combined commit has no complete passing host checks".to_owned(),
        )
    } else if let Some(missing) = registered_checks_gap(db, gate, &combined)? {
        (FailureCategory::HostCheckFailed, missing)
    } else {
        return Ok(None);
    };
    Ok(Some(StructuredFailureReceipt {
        category,
        tier: ProtectedActionTier::Ordinary,
        summary,
        affected_paths: gate.scope_violations.clone(),
        expected_sha: Some(combined),
        observed_sha: Some(gate.head_sha.clone()),
        recoverable: true,
        next_action: "Run the full gate on the combined commit, then approve that commit"
            .to_owned(),
        evidence_refs: vec![format!("pr_gate:{}", gate.id)],
        recorded_at: now(db)?,
    }))
}

/// The one phase list for binding: an approved or delivering gate is fixed.
fn may_bind_combination(gate: &PrGateDto) -> bool {
    !gate.auto_merge_armed
        && !terminal_gate(gate.status)
        && !matches!(
            gate.status,
            PrGateStatus::Approved | PrGateStatus::AwaitingMerger | PrGateStatus::AutoMergeArmed
        )
}

/// Snapshot taken before waiting for a gate. A Pause followed by Resume
/// invalidates outstanding requests even if both occur within one clock tick.
#[derive(Clone, Copy)]
pub struct GateActionWindow(i64);

impl GateActionWindow {
    fn open(self, db: &Connection) -> Result<bool> {
        // Pruning may remove a Pause from the public log. If the interval no
        // longer fits, require a fresh approval rather than infer continuity.
        Ok(db.query_row(
            "SELECT paused=0
                AND COALESCE((SELECT MIN(seq) FROM change_log), 1) <= ?1+1
                AND NOT EXISTS(SELECT 1 FROM change_log WHERE seq>?1 AND topic='pause')
             FROM host_pause_state WHERE singleton=1",
            [self.0],
            |r| r.get(0),
        )?)
    }
}

fn load_pause(db: &Connection) -> Result<PauseStateDto> {
    Ok(db.query_row(
        "SELECT paused,reason,updated_at FROM host_pause_state WHERE singleton=1",
        [],
        |r| {
            Ok(PauseStateDto {
                paused: r.get(0)?,
                reason: r.get(1)?,
                updated_at: r.get(2)?,
            })
        },
    )?)
}

fn ids(db: &Connection, sql: &str) -> Result<Vec<String>> {
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn remote_merge_anomaly(
    db: &Connection,
    gate: &PrGateDto,
    merged_by: Option<&str>,
) -> Result<(bool, Option<&'static str>)> {
    let designated = gate.scm_policy == Some(polyclave_proto::ScmPolicy::DesignatedMerger);
    let unapproved = designated && gate.status != PrGateStatus::AwaitingMerger;
    let anomaly = if designated {
        // The host's invitation records the exact approved head; a
        // status by itself cannot attest approval of this revision.
        let invited: Option<String> = db.query_row(
            "SELECT merger_comment_sha FROM pr_gates WHERE id=?1",
            [&gate.id],
            |r| r.get(0),
        )?;
        let expected = gate
            .merger_login
            .as_deref()
            .filter(|s| !s.trim().is_empty());
        let actual = merged_by.filter(|s| !s.trim().is_empty());
        if unapproved || invited.as_deref() != Some(gate.head_sha.as_str()) {
            Some("merged_without_host_approval: designated merger lacks approval for this head")
        } else {
            match (expected, actual) {
                (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => None,
                (Some(_), Some(_)) => Some("designated merger does not match"),
                (None, _) => Some("designated merger account is not configured"),
                (_, None) => Some("designated merger identity is missing"),
            }
        }
    } else {
        None
    };
    Ok((unapproved, anomaly))
}

impl Store {
    // ---- Council ----------------------------------------------------------

    /// Avoid initializing a provider for an out-of-scope new request. The
    /// writer checks again before binding the new meeting.
    pub fn check_council_scope(
        &self,
        repo: &str,
        hub: Option<&str>,
        ticket: Option<&str>,
    ) -> Result<()> {
        self.read(|db| council_owner(db, repo, hub, ticket).map(|_| ()))
    }

    /// Authorize before loading any payload, even when a terminal meeting is
    /// about to be returned without running a single seat.
    pub fn council_in_scope(
        &self,
        id: &str,
        repo: &str,
        hub: Option<&str>,
        ticket: Option<&str>,
    ) -> Result<(CouncilDto, PlanningPreference, Option<String>)> {
        self.read(|db| {
            let tx = db.unchecked_transaction()?;
            let owner = council_owner(&tx, repo, hub, ticket)?;
            let (preference, plan) = tx
                .query_row(
                    "SELECT preference,execution_json FROM councils WHERE id=?1 AND repo_cwd=?2
                 AND ticket_id IS ?3 AND (owner_hub_id IS NULL OR owner_hub_id=?4)",
                    params![id, repo, ticket, owner],
                    |r| Ok((decode_enum(&r.get::<_, String>(0)?)?, r.get(1)?)),
                )
                .optional()?
                .ok_or(Error::NotFound)?;
            let council = load_council(&tx, id)?;
            tx.commit()?;
            Ok((council, preference, plan))
        })
    }

    pub fn create_council(&self, input: NewCouncil) -> Result<CouncilDto> {
        self.create_council_for_hub(input, None, None)
    }

    /// Private execution evidence is committed with the initial row and never
    /// projected into a blind DTO or its change event.
    pub fn create_council_for_hub(
        &self,
        input: NewCouncil,
        hub: Option<String>,
        execution_json: Option<String>,
    ) -> Result<CouncilDto> {
        ensure(
            !input.prompt.trim().is_empty() && !input.repo_cwd.is_empty(),
            "council prompt and repository are required",
        )?;
        self.write(move |db| {
            let owner = council_owner(db, &input.repo_cwd, hub.as_deref(), input.ticket_id.as_deref())?;
            let id = new_id('c');
            db.execute(
                "INSERT INTO councils(id,ticket_id,repo_cwd,level,status,prompt,preference,created_at,owner_hub_id,execution_json)
                 VALUES(?1,?2,?3,?4,'running',?5,?6,?7,?8,?9)",
                params![
                    id,
                    input.ticket_id,
                    input.repo_cwd,
                    enum_value(input.level)?,
                    input.prompt,
                    enum_value(input.preference)?,
                    now(db)?,
                    owner,
                    execution_json
                ],
            )?;
            publish_council(db, &id)
        })
    }

    /// Idempotent on `(council_id, label)` with the same `input_hash`; a
    /// different hash for an existing label is a conflict.
    pub fn add_council_proposal(&self, council_id: &str, input: NewProposal) -> Result<CouncilDto> {
        ensure(
            !input.label.is_empty() && !input.input_hash.is_empty(),
            "proposal label and input hash are required",
        )?;
        let council_id = council_id.to_owned();
        self.write(move |db| {
            if council_status(db, &council_id)? != CouncilStatus::Running {
                return Err(Error::ConflictError);
            }
            let existing: Option<String> = db
                .query_row(
                    "SELECT input_hash FROM council_proposals WHERE council_id=?1 AND label=?2",
                    params![council_id, input.label],
                    |r| r.get(0),
                )
                .optional()?;
            match existing {
                Some(hash) if hash == input.input_hash => return load_council(db, &council_id),
                Some(_) => return Err(Error::ConflictError),
                None => {}
            }
            db.execute(
                "INSERT INTO council_proposals(id,council_id,label,vendor,model,payload_json,input_hash,created_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    new_id('p'),
                    council_id,
                    input.label,
                    enum_value(input.vendor)?,
                    input.model,
                    serde_json::to_string(&input.payload)?,
                    input.input_hash,
                    now(db)?
                ],
            )?;
            publish_council(db, &council_id)
        })
    }

    /// Read a whole replay set before launching any missing siblings.
    pub fn council_steps(
        &self,
        council_id: &str,
    ) -> Result<std::collections::BTreeMap<String, CouncilCheckpoint>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT step_key,input_hash,output_json FROM council_checkpoints WHERE council_id=?1"
            )?;
            let rows = stmt.query_map([council_id], |row| {
                Ok((row.get(0)?, CouncilCheckpoint {
                    input_hash: row.get(1)?,
                    output: parse_json(row.get(2)?, 2)?,
                }))
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn council_checkpoint(
        &self,
        council_id: &str,
        step_key: &str,
    ) -> Result<Option<CouncilCheckpoint>> {
        self.read(|db| {
            let row: Option<(String, String)> = db
                .query_row(
                    "SELECT input_hash,output_json FROM council_checkpoints
                     WHERE council_id=?1 AND step_key=?2",
                    params![council_id, step_key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            row.map(|(input_hash, output)| {
                Ok(CouncilCheckpoint {
                    input_hash,
                    output: serde_json::from_str(&output)?,
                })
            })
            .transpose()
        })
    }

    /// First write wins: replaying a step with the same input hash returns the
    /// stored output unchanged; a different input hash is a conflict.
    pub fn record_council_checkpoint(
        &self,
        council_id: &str,
        step_key: &str,
        input_hash: &str,
        output: Value,
    ) -> Result<Value> {
        ensure(
            !step_key.is_empty() && !input_hash.is_empty(),
            "checkpoint key and input hash are required",
        )?;
        let (council_id, step_key, input_hash) = (
            council_id.to_owned(),
            step_key.to_owned(),
            input_hash.to_owned(),
        );
        self.write(move |db| {
            let status = council_status(db, &council_id)?;
            let existing: Option<(String, String)> = db
                .query_row(
                    "SELECT input_hash,output_json FROM council_checkpoints
                     WHERE council_id=?1 AND step_key=?2",
                    params![council_id, step_key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((hash, stored)) = existing {
                return if hash == input_hash {
                    Ok(serde_json::from_str(&stored)?)
                } else {
                    Err(Error::ConflictError)
                };
            }
            if status != CouncilStatus::Running {
                return Err(Error::ConflictError);
            }
            db.execute(
                "INSERT INTO council_checkpoints(council_id,step_key,input_hash,output_json,created_at)
                 VALUES(?1,?2,?3,?4,?5)",
                params![
                    council_id,
                    step_key,
                    input_hash,
                    serde_json::to_string(&output)?,
                    now(db)?
                ],
            )?;
            Ok(output)
        })
    }

    /// Moves an open council to `Running`, `AwaitingUser`, `Cancelled` or
    /// `Failed`. `Decided` is only reachable through [`Store::resolve_council`].
    pub fn update_council_status(
        &self,
        council_id: &str,
        status: CouncilStatus,
        escalation_reasons: Option<Vec<String>>,
    ) -> Result<CouncilDto> {
        ensure(
            status != CouncilStatus::Decided,
            "use resolve_council to decide a council",
        )?;
        let council_id = council_id.to_owned();
        self.write(move |db| {
            if !open_council(council_status(db, &council_id)?) {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE councils SET status=?2 WHERE id=?1",
                params![council_id, enum_value(status)?],
            )?;
            if let Some(reasons) = escalation_reasons {
                db.execute(
                    "UPDATE councils SET escalation_reasons_json=?2 WHERE id=?1",
                    params![council_id, serde_json::to_string(&reasons)?],
                )?;
            }
            publish_council(db, &council_id)
        })
    }

    pub fn update_council_proposal_payloads(
        &self,
        council_id: &str,
        updates: Vec<(String, String)>,
    ) -> Result<()> {
        let council_id = council_id.to_owned();
        self.write(move |db| {
            if council_status(db, &council_id)? != CouncilStatus::Running {
                return Err(Error::ConflictError);
            }
            for (label, payload_json) in updates {
                db.execute(
                    "UPDATE council_proposals SET payload_json=?3 WHERE council_id=?1 AND label=?2",
                    params![council_id, label, payload_json],
                )?;
            }
            Ok(())
        })
    }

    /// Records the chosen label and reveals proposal attribution.
    pub fn resolve_council(
        &self,
        council_id: &str,
        chosen_label: &str,
        decision_note: Option<String>,
    ) -> Result<CouncilDto> {
        let (council_id, chosen_label) = (council_id.to_owned(), chosen_label.to_owned());
        self.write(move |db| {
            if !open_council(council_status(db, &council_id)?) {
                return Err(Error::ConflictError);
            }
            let known: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM council_proposals WHERE council_id=?1 AND label=?2)",
                params![council_id, chosen_label],
                |r| r.get(0),
            )?;
            if !known {
                return Err(Error::Invalid("unknown proposal label"));
            }
            db.execute(
                "UPDATE councils SET status='decided',chosen_label=?2,decision_note=?3,decided_at=?4
                 WHERE id=?1",
                params![council_id, chosen_label, decision_note, now(db)?],
            )?;
            publish_council(db, &council_id)
        })
    }

    pub fn council(&self, council_id: &str) -> Result<CouncilDto> {
        self.read(|db| load_council(db, council_id))
    }

    pub fn list_councils(&self) -> Result<Vec<CouncilDto>> {
        self.read(|db| {
            ids(
                db,
                "SELECT id FROM councils ORDER BY created_at DESC, rowid DESC",
            )?
            .iter()
            .map(|id| load_council(db, id))
            .collect()
        })
    }

    // ---- PR gate ----------------------------------------------------------

    pub fn create_pr_gate(&self, input: NewPrGate) -> Result<PrGateDto> {
        self.create_pr_gate_with_review_mode(input, None)
    }

    pub fn pr_gate_review_mode(&self, gate_id: &str) -> Result<Option<String>> {
        self.read(|db| {
            db.query_row(
                "SELECT review_mode FROM pr_gates WHERE id=?1",
                [gate_id],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
    }

    pub fn create_pr_gate_with_review_mode(
        &self,
        input: NewPrGate,
        review_mode: Option<String>,
    ) -> Result<PrGateDto> {
        self.create_pr_gate_with_policy(input, review_mode, None, None)
    }
    pub fn create_pr_gate_with_policy(
        &self,
        input: NewPrGate,
        review_mode: Option<String>,
        scm_policy: Option<polyclave_proto::ScmPolicy>,
        merger_login: Option<String>,
    ) -> Result<PrGateDto> {
        ensure(
            !input.repo_slug.is_empty()
                && !input.branch.is_empty()
                && !input.base_sha.is_empty()
                && !input.head_sha.is_empty(),
            "pr gate repository, branch and commits are required",
        )?;
        self.write(move |db| {
            let ticket: Option<String> = db
                .query_row(
                    "SELECT ticket_id FROM runs WHERE id=?1",
                    [&input.run_id],
                    |r| r.get(0),
                )
                .optional()?;
            let ticket = ticket.ok_or(Error::NotFound)?;
            let closed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM tickets WHERE id=?1 AND status IN ('done','cancelled'))",
                [&ticket], |r| r.get(0),
            )?;
            if closed {
                return Err(Error::Refused("cannot open a PR gate for a closed ticket".into()));
            }
            let sibling_active: bool = db.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM pr_gates
                    WHERE run_id = ?1
                      AND kind = 'per_run'
                      AND (auto_merge_armed = 1
                           OR status IN ('pending', 'reviewing', 'revise_requested', 'awaiting_human_approval', 'awaiting_checks', 'awaiting_merger', 'approved', 'auto_merge_armed'))
                )",
                [&input.run_id],
                |r| r.get(0),
            )?;
            if sibling_active {
                return Err(Error::ConflictError);
            }
            let id = new_id('g');
            let at = now(db)?;
            db.execute(
                "INSERT INTO pr_gates(id,run_id,ticket_id,kind,job_branch,repo_slug,branch,base_sha,head_sha,status,
                    touched_paths_json,created_at,updated_at,review_mode,scm_policy,merger_login,base_branch)
                 VALUES(?1,?2,?3,'per_run',NULL,?4,?5,?6,?7,'pending',?8,?9,?9,?10,?11,?12,
                        (SELECT base_branch FROM runs WHERE id=?2))",
                params![
                    id,
                    input.run_id,
                    ticket,
                    input.repo_slug,
                    input.branch,
                    input.base_sha,
                    input.head_sha,
                    serde_json::to_string(&input.touched_paths)?,
                    at,
                    review_mode,
                    scm_policy.map(enum_value).transpose()?,
                    merger_login
                ],
            )?;
            publish_pr_gate(db, &id)
        })
    }

    pub fn create_job_branch_pr_gate(
        &self,
        input: NewJobBranchPrGate,
        review_mode: Option<String>,
        scm_policy: Option<polyclave_proto::ScmPolicy>,
        merger_login: Option<String>,
    ) -> Result<PrGateDto> {
        ensure(
            !input.repo_slug.is_empty()
                && !input.job_branch.is_empty()
                && input.job_branch.starts_with("lead/")
                && !input.base_branch.trim().is_empty()
                && !input.base_sha.is_empty()
                && !input.head_sha.is_empty(),
            "job branch gate repository, lead/<job> branch, base branch and commits are required",
        )?;
        self.write(move |db| {
            let run_row: Option<(String, String)> = db
                .query_row(
                    "SELECT ticket_id, repo_cwd FROM runs WHERE id=?1",
                    [&input.run_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (run_ticket, repo_cwd) = run_row.ok_or(Error::NotFound)?;
            if run_ticket != input.ticket_id {
                return Err(Error::ConflictError);
            }
            let closed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM tickets WHERE id=?1 AND status IN ('done','cancelled'))",
                [&input.ticket_id],
                |r| r.get(0),
            )?;
            if closed {
                return Err(Error::Refused(
                    "cannot open a PR gate for a closed ticket".into(),
                ));
            }
            let branch_active: bool = db.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM pr_gates g
                    JOIN tickets t ON t.id = g.ticket_id
                    WHERE g.kind = 'job_branch'
                      AND g.job_branch = ?1
                      AND t.repo_cwd = ?2
                      AND (g.auto_merge_armed = 1
                           OR g.status IN ('pending', 'scope_violation', 'reviewing', 'revise_requested',
                                           'awaiting_human_approval', 'awaiting_checks', 'awaiting_merger',
                                           'approved', 'auto_merge_armed', 'paused'))
                )",
                params![input.job_branch, repo_cwd],
                |r| r.get(0),
            )?;
            if branch_active {
                return Err(Error::ConflictError);
            }
            let id = new_id('g');
            let at = now(db)?;
            db.execute(
                "INSERT INTO pr_gates(id,run_id,ticket_id,kind,job_branch,base_branch,repo_slug,branch,base_sha,head_sha,status,
                    touched_paths_json,created_at,updated_at,review_mode,scm_policy,merger_login)
                 VALUES(?1,?2,?3,'job_branch',?4,?5,?6,?4,?7,?8,'pending',?9,?10,?10,?11,?12,?13)",
                params![
                    id,
                    input.run_id,
                    input.ticket_id,
                    input.job_branch,
                    input.base_branch,
                    input.repo_slug,
                    input.base_sha,
                    input.head_sha,
                    serde_json::to_string(&input.touched_paths)?,
                    at,
                    review_mode,
                    scm_policy.map(enum_value).transpose()?,
                    merger_login
                ],
            )?;
            publish_pr_gate(db, &id)
        })
    }

    pub fn active_job_branch_gate(
        &self,
        ticket_id: &str,
        job_branch: &str,
    ) -> Result<Option<PrGateDto>> {
        let (ticket_id, job_branch) = (ticket_id.to_owned(), job_branch.to_owned());
        self.read(move |db| {
            let id: Option<String> = db
                .query_row(
                    "SELECT id FROM pr_gates
                     WHERE ticket_id=?1 AND kind='job_branch' AND job_branch=?2
                       AND (auto_merge_armed = 1
                            OR status IN ('pending', 'scope_violation', 'reviewing', 'revise_requested',
                                          'awaiting_human_approval', 'awaiting_checks', 'awaiting_merger',
                                          'approved', 'auto_merge_armed', 'paused'))
                     ORDER BY rowid DESC LIMIT 1",
                    params![ticket_id, job_branch],
                    |r| r.get(0),
                )
                .optional()?;
            id.map(|id| load_pr_gate(db, &id)).transpose()
        })
    }

    /// Marks a host check command as started (`status = 'running'`, `passed = 0`)
    /// before executing it, so a daemon crash mid-check is never treated as passed.
    pub fn begin_pr_gate_check(
        &self,
        gate_id: &str,
        checked_sha: &str,
        command: &str,
    ) -> Result<()> {
        ensure(
            !command.trim().is_empty() && !checked_sha.trim().is_empty(),
            "check command and sha are required",
        )?;
        let (gate_id, checked_sha, command) = (
            gate_id.to_owned(),
            checked_sha.to_owned(),
            command.to_owned(),
        );
        self.write(move |db| {
            let (_, armed, _) = gate_state(db, &gate_id)?;
            if armed {
                return Err(Error::ConflictError);
            }
            let id = new_id('k');
            let at = now(db)?;
            db.execute(
                "DELETE FROM pr_gate_checks
                 WHERE pr_gate_id=?1 AND checked_sha=?2 AND command=?3",
                params![gate_id, checked_sha, command],
            )?;
            db.execute(
                "INSERT INTO pr_gate_checks(id,pr_gate_id,checked_sha,command,exit_status,output,passed,skipped,status,recorded_at)
                 VALUES(?1,?2,?3,?4,-1,'',0,0,'running',?5)",
                params![id, gate_id, checked_sha, command, at],
            )?;
            Ok(())
        })
    }

    /// Returns commands that have already finished and passed (without being skipped) for `(gate_id, checked_sha)`.
    pub fn finished_passed_pr_gate_checks(
        &self,
        gate_id: &str,
        checked_sha: &str,
    ) -> Result<Vec<String>> {
        let (gate_id, checked_sha) = (gate_id.to_owned(), checked_sha.to_owned());
        self.read(move |db| {
            let mut stmt = db.prepare(
                "SELECT command FROM pr_gate_checks
                 WHERE pr_gate_id=?1 AND checked_sha=?2 AND status='finished' AND passed=1 AND skipped=0",
            )?;
            let rows = stmt
                .query_map(params![gate_id, checked_sha], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(rows)
        })
    }

    pub fn record_pr_gate_check(&self, gate_id: &str, check: NewPrGateCheck) -> Result<PrGateDto> {
        self.record_pr_gate_check_counted(gate_id, check, None)
    }

    /// Records a check with its parsed test counts; `None` is stored as NULL.
    pub fn record_pr_gate_check_counted(
        &self,
        gate_id: &str,
        check: NewPrGateCheck,
        counts: Option<PrGateTestCounts>,
    ) -> Result<PrGateDto> {
        ensure(
            !check.command.trim().is_empty() && !check.checked_sha.trim().is_empty(),
            "check command and sha are required",
        )?;
        const MAX_CHECK_OUTPUT_BYTES: usize = 8192;
        let output = if check.output.len() <= MAX_CHECK_OUTPUT_BYTES {
            check.output
        } else {
            let cut = check.output.floor_char_boundary(MAX_CHECK_OUTPUT_BYTES);
            format!("{}\n[output truncated]", &check.output[..cut])
        };
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            let (_, armed, _) = gate_state(db, &gate_id)?;
            if armed {
                return Err(Error::ConflictError);
            }
            let id = new_id('k');
            let at = now(db)?;
            db.execute(
                "DELETE FROM pr_gate_checks
                 WHERE pr_gate_id=?1 AND checked_sha=?2 AND command=?3",
                params![gate_id, check.checked_sha, check.command],
            )?;
            db.execute(
                "INSERT INTO pr_gate_checks(id,pr_gate_id,checked_sha,command,exit_status,output,passed,skipped,status,recorded_at,tests_passed,tests_failed,tests_ignored)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'finished',?9,?10,?11,?12)",
                params![
                    id,
                    gate_id,
                    check.checked_sha,
                    check.command,
                    check.exit_status,
                    output,
                    i64::from(check.passed),
                    i64::from(check.skipped),
                    at,
                    counts.map(|c| c.passed),
                    counts.map(|c| c.failed),
                    counts.map(|c| c.ignored)
                ],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Commit a reply only against the same phase and head. Terminal facts
    /// may settle a paused gate; an old observation must never roll one back.
    pub fn transition_current_gate(
        &self,
        gate: &PrGateDto,
        next: PrGateStatus,
    ) -> Result<PrGateDto> {
        ensure(
            matches!(
                (gate.status, next),
                (_, PrGateStatus::Merged)
                    | (PrGateStatus::Failed, PrGateStatus::Pending)
                    | (PrGateStatus::AwaitingChecks, PrGateStatus::AwaitingChecks)
                    | (PrGateStatus::Approved, PrGateStatus::Paused)
                    | (
                        PrGateStatus::AwaitingHumanApproval,
                        PrGateStatus::AwaitingMerger
                    )
            ),
            "unsupported guarded gate transition",
        )?;
        let (id, phase, expected) = (gate.id.clone(), gate.status, gate.head_sha.clone());
        self.write(move |db| {
            let (status, armed, head) = gate_state(db, &id)?;
            // A reset requires an explicit matching failed snapshot; no
            // asynchronous setter may revive a terminal gate by ID alone.
            let reset = phase == PrGateStatus::Failed && next == PrGateStatus::Pending;
            if phase != status
                || head != expected
                || (armed && next != PrGateStatus::Merged)
                || (terminal_gate(status) && !reset)
            {
                return Err(Error::ConflictError);
            }
            write_gate_status(db, &id, next)
        })
    }

    /// Generic status transition. Arming goes through [`Store::arm_auto_merge`]
    /// and an armed gate must be disarmed through [`Store::disarm_auto_merge`].
    pub fn set_pr_gate_status(&self, gate_id: &str, status: PrGateStatus) -> Result<PrGateDto> {
        ensure(
            status != PrGateStatus::AutoMergeArmed,
            "use arm_auto_merge to arm a pr gate",
        )?;
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            let (current, armed, _) = gate_state(db, &gate_id)?;
            if terminal_gate(current) {
                return load_pr_gate(db, &gate_id);
            }
            if armed && status != PrGateStatus::Merged {
                return Err(Error::ConflictError);
            }
            write_gate_status(db, &gate_id, status)
        })
    }

    /// Records a sanitized explanation alongside the failed status atomically.
    pub fn set_pr_gate_failed(&self, gate_id: &str, detail: &str) -> Result<PrGateDto> {
        self.fail_gate(gate_id, detail, None)
    }

    pub fn fail_pr_gate_with_receipt(
        &self,
        gate_id: &str,
        detail: &str,
        receipt: &StructuredFailureReceipt,
    ) -> Result<PrGateDto> {
        self.fail_gate(gate_id, detail, Some(receipt))
    }

    fn fail_gate(
        &self,
        gate_id: &str,
        detail: &str,
        receipt: Option<&StructuredFailureReceipt>,
    ) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        let detail = detail.to_owned();
        let receipt = receipt.map(serde_json::to_string).transpose()?;
        self.write(move |db| {
            let (current, armed, _) = gate_state(db, &gate_id)?;
            if terminal_gate(current) {
                return load_pr_gate(db, &gate_id);
            }
            if armed {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET status='failed', status_detail=?2, failure_receipt_json=?3
                 WHERE id=?1",
                params![gate_id, detail, receipt],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Escalates without a structured reason, so an older receipt is dropped.
    pub fn set_pr_gate_escalated_detail(&self, gate_id: &str, detail: &str) -> Result<PrGateDto> {
        self.escalate_gate(gate_id, Some(detail), None)
    }

    /// Escalates and records why in the same write.
    pub fn escalate_pr_gate_with_receipt(
        &self,
        gate_id: &str,
        detail: Option<&str>,
        receipt: &StructuredFailureReceipt,
    ) -> Result<PrGateDto> {
        self.escalate_gate(gate_id, detail, Some(receipt))
    }

    fn escalate_gate(
        &self,
        gate_id: &str,
        detail: Option<&str>,
        receipt: Option<&StructuredFailureReceipt>,
    ) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        let detail = detail.map(str::to_owned);
        let receipt = receipt.map(serde_json::to_string).transpose()?;
        self.write(move |db| {
            let (status, armed, _) = gate_state(db, &gate_id)?;
            if armed {
                return Err(Error::ConflictError);
            }
            // Without a detail there is nothing to add to an earlier escalation.
            if matches!(status, PrGateStatus::Merged | PrGateStatus::Failed)
                || (status == PrGateStatus::Escalated && detail.is_none())
            {
                return load_pr_gate(db, &gate_id);
            }
            db.execute(
                "UPDATE pr_gates SET status='escalated', status_detail=?2, failure_receipt_json=?3
                 WHERE id=?1",
                params![gate_id, detail, receipt],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Records why a gate was refused without changing its status. A closed
    /// gate keeps the receipt that closed it.
    pub fn record_pr_gate_failure_receipt(
        &self,
        gate_id: &str,
        receipt: &StructuredFailureReceipt,
    ) -> Result<()> {
        let gate_id = gate_id.to_owned();
        let receipt = serde_json::to_string(receipt)?;
        self.write(move |db| {
            let (status, _, _) = gate_state(db, &gate_id)?;
            if !terminal_gate(status) {
                db.execute(
                    "UPDATE pr_gates SET failure_receipt_json=?2 WHERE id=?1",
                    params![gate_id, receipt],
                )?;
            }
            Ok(())
        })
    }

    /// The latest failure, until an approval or a verified combination clears it.
    pub fn pr_gate_failure_receipt(
        &self,
        gate_id: &str,
    ) -> Result<Option<StructuredFailureReceipt>> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            let raw: Option<Option<String>> = db
                .query_row(
                    "SELECT failure_receipt_json FROM pr_gates WHERE id=?1",
                    [&gate_id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(raw
                .ok_or(Error::NotFound)?
                .map(|text| parse_json(text, 0))
                .transpose()?)
        })
    }

    /// The only commit whose evidence can approve this gate, if it is bound.
    pub fn pr_gate_combined_head(&self, gate_id: &str) -> Result<Option<String>> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            db.query_row(
                "SELECT combined_head_sha FROM pr_gates WHERE id=?1",
                [&gate_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound)
        })
    }

    /// Records the live `(branch, sha)` tips under which the gate was opened, or
    /// bound to a combination, with the candidate `head_sha`.
    pub fn record_pr_gate_tips(
        &self,
        gate_id: &str,
        head_sha: &str,
        tips: &[(String, String)],
    ) -> Result<()> {
        let gate_id = gate_id.to_owned();
        let record = serde_json::to_string(&(head_sha, tips))?;
        self.write(move |db| {
            let changed = db.execute(
                "UPDATE pr_gates SET bound_tips_json=?2 WHERE id=?1",
                [&gate_id, &record],
            )?;
            if changed == 0 {
                return Err(Error::NotFound);
            }
            Ok(())
        })
    }

    /// The tips recorded for the gate's present candidate. `None` when there are
    /// none, or when the candidate has changed since.
    pub fn pr_gate_tips(&self, gate_id: &str) -> Result<Option<Vec<(String, String)>>> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            let (head, raw): (String, Option<String>) = db
                .query_row(
                    "SELECT head_sha,bound_tips_json FROM pr_gates WHERE id=?1",
                    [&gate_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or(Error::NotFound)?;
            let Some(raw) = raw else {
                return Ok(None);
            };
            let (recorded, tips): (String, Vec<(String, String)>) = serde_json::from_str(&raw)?;
            Ok((recorded == head).then_some(tips))
        })
    }

    /// The path scope recorded on the gate at admission. A verified combination
    /// adds the scopes of the other Tickets it proved.
    pub fn pr_gate_touched_paths(&self, gate_id: &str) -> Result<Vec<String>> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            let raw: Option<String> = db
                .query_row(
                    "SELECT touched_paths_json FROM pr_gates WHERE id=?1",
                    [&gate_id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(serde_json::from_str(&raw.ok_or(Error::NotFound)?)?)
        })
    }

    /// Refuses a gate that is closed, approved or already being delivered.
    pub fn check_combination_phase(&self, gate_id: &str) -> Result<()> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            if !may_bind_combination(&load_pr_gate(db, &gate_id)?)
                || settlement::journal(db, &gate_id)?.is_some()
            {
                return Err(Error::ConflictError);
            }
            Ok(())
        })
    }

    /// Records a verified combination for the candidate that was read as
    /// `gate`. A bound gate stays bound: a later combination that needs no full
    /// gate by itself moves the binding, but never removes it.
    pub fn record_verified_combination(
        &self,
        gate: &PrGateDto,
        combined_head_sha: &str,
        requires_full_gate: bool,
    ) -> Result<()> {
        ensure(
            !combined_head_sha.is_empty(),
            "combined head sha is required",
        )?;
        let (snapshot, combined) = (gate.clone(), combined_head_sha.to_owned());
        self.write(move |db| {
            let current = load_pr_gate(db, &snapshot.id)?;
            if !may_bind_combination(&current)
                || current.head_sha != snapshot.head_sha
                || settlement::journal(db, &snapshot.id)?.is_some()
            {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET failure_receipt_json=NULL,
                     combined_head_sha=CASE WHEN ?3 OR combined_head_sha IS NOT NULL THEN ?2 END
                 WHERE id=?1",
                params![snapshot.id, combined, requires_full_gate],
            )?;
            Ok(())
        })
    }

    /// Makes the verified combined commit the candidate of the gate that was read
    /// as `gate`, in the same write that binds it. The gate starts again in
    /// `pending`, so reviews and host checks run on exactly that commit; older
    /// reviews and checks stay as history of their own commits.
    ///
    /// The caller must have stored the commit first. A gate that already waits
    /// for a person with complete evidence on this commit keeps that evidence.
    pub fn materialize_verified_combination(
        &self,
        gate: &PrGateDto,
        combined_head_sha: &str,
        touched_paths: &[String],
    ) -> Result<PrGateDto> {
        ensure(
            !combined_head_sha.is_empty(),
            "combined head sha is required",
        )?;
        let (snapshot, combined) = (gate.clone(), combined_head_sha.to_owned());
        let touched_paths = serde_json::to_string(touched_paths)?;
        self.write(move |db| {
            let id = &snapshot.id;
            let current = load_pr_gate(db, id)?;
            if !may_bind_combination(&current)
                || current.status != snapshot.status
                || current.head_sha != snapshot.head_sha
                || current.base_sha != snapshot.base_sha
                || settlement::journal(db, id)?.is_some()
            {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET combined_head_sha=?2, touched_paths_json=?3,
                     failure_receipt_json=NULL WHERE id=?1",
                params![id, combined, touched_paths],
            )?;
            let complete = current.status == PrGateStatus::AwaitingHumanApproval
                && combined_evidence_gap(db, &load_pr_gate(db, id)?)?.is_none();
            if !complete {
                db.execute(
                    "UPDATE pr_gates SET head_sha=?2, status='pending', status_detail=NULL,
                         scope_violations_json='[]', revise_rounds=0, approved_at=NULL
                     WHERE id=?1",
                    params![id, combined],
                )?;
            }
            publish_pr_gate(db, id)
        })
    }

    /// Records and returns why the bound combined commit cannot be approved
    /// yet. `None` when nothing is missing or the gate is not bound.
    pub fn refuse_incomplete_combination(
        &self,
        gate_id: &str,
    ) -> Result<Option<StructuredFailureReceipt>> {
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            let gate = load_pr_gate(db, &gate_id)?;
            if terminal_gate(gate.status) {
                return Ok(None);
            }
            let gap = combined_evidence_gap(db, &gate)?;
            if let Some(receipt) = &gap {
                db.execute(
                    "UPDATE pr_gates SET failure_receipt_json=?2 WHERE id=?1",
                    params![gate_id, serde_json::to_string(receipt)?],
                )?;
            }
            Ok(gap)
        })
    }

    /// The refusal rolled its own write back, so its reason is stored after it.
    fn keep_combination_refusal<T>(&self, gate_id: &str, result: Result<T>) -> Result<T> {
        if matches!(result, Err(Error::ConflictError)) {
            let _ = self.refuse_incomplete_combination(gate_id);
        }
        result
    }

    pub fn set_pr_gate_awaiting_checks_detail(
        &self,
        gate_id: &str,
        detail: &str,
    ) -> Result<PrGateDto> {
        self.await_checks(gate_id, detail, None)
    }

    /// A failed check keeps the gate waiting; its reason is the same write.
    pub fn record_pr_gate_check_failure(
        &self,
        gate_id: &str,
        detail: &str,
        receipt: &StructuredFailureReceipt,
    ) -> Result<PrGateDto> {
        self.await_checks(gate_id, detail, Some(receipt))
    }

    fn await_checks(
        &self,
        gate_id: &str,
        detail: &str,
        receipt: Option<&StructuredFailureReceipt>,
    ) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        let detail = detail.to_owned();
        let receipt = receipt.map(serde_json::to_string).transpose()?;
        self.write(move |db| {
            let (status, armed, _) = gate_state(db, &gate_id)?;
            if armed {
                return Err(Error::ConflictError);
            }
            if matches!(
                status,
                PrGateStatus::Escalated | PrGateStatus::Merged | PrGateStatus::Failed
            ) {
                return load_pr_gate(db, &gate_id);
            }
            db.execute(
                "UPDATE pr_gates SET status='awaiting_checks', status_detail=?2,
                     failure_receipt_json=COALESCE(?3, failure_receipt_json) WHERE id=?1",
                params![gate_id, detail, receipt],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Records a commit SHA produced by a gate's own fix round for `ticket_id`.
    pub fn record_pr_gate_fix_commit(
        &self,
        gate_id: &str,
        ticket_id: &str,
        sha: &str,
    ) -> Result<()> {
        ensure(
            !gate_id.trim().is_empty() && !ticket_id.trim().is_empty() && !sha.trim().is_empty(),
            "gate id, ticket id, and commit sha are required",
        )?;
        let (gate_id, ticket_id, sha) = (gate_id.to_owned(), ticket_id.to_owned(), sha.to_owned());
        self.write(move |db| {
            let gate_ticket: Option<String> = db
                .query_row(
                    "SELECT ticket_id FROM pr_gates WHERE id=?1",
                    [&gate_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(gate_ticket) = gate_ticket else {
                return Err(Error::NotFound);
            };
            if gate_ticket != ticket_id {
                return Err(Error::ConflictError);
            }
            db.execute(
                "INSERT OR IGNORE INTO pr_gate_fix_commits(pr_gate_id, ticket_id, sha, recorded_at)
                 VALUES(?1, ?2, ?3, ?4)",
                params![gate_id, ticket_id, sha, now(db)?],
            )?;
            Ok(())
        })
    }

    pub fn pr_gate_fix_commits_for_ticket(&self, ticket_id: &str) -> Result<Vec<String>> {
        let ticket_id = ticket_id.to_owned();
        self.read(move |db| {
            let mut stmt =
                db.prepare("SELECT DISTINCT sha FROM pr_gate_fix_commits WHERE ticket_id=?1")?;
            let rows = stmt
                .query_map([&ticket_id], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(rows)
        })
    }

    /// Returns `(run_base_sha, result_sha, attempt_from_sha)` for every R1-verified
    /// Run of `ticket_id` whose `submit_result` receipt matches `result_sha`.
    pub fn trusted_ticket_run_commit_ranges(
        &self,
        ticket_id: &str,
    ) -> Result<Vec<(String, String, String)>> {
        let ticket = ticket_id.to_owned();
        self.read(move |db| {
            let mut stmt = db.prepare(
                "SELECT r.base_sha, r.result_sha, COALESCE(a.from_sha, '')
                 FROM runs r
                 JOIN attempts a ON a.id = r.accepted_attempt_id
                 JOIN results res ON res.attempt_id = a.id AND res.accepted = 1
                 WHERE r.ticket_id = ?1
                   AND r.status = 'done'
                   AND r.result_source = 'agent'
                   AND r.detail IS NULL
                   AND r.result_sha IS NOT NULL
                   AND TRIM(r.result_sha) != ''
                   AND json_extract(res.payload_json, '$.sha') = r.result_sha",
            )?;
            let rows = stmt
                .query_map([&ticket], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Registers the commits the host itself created by replaying the R1-verified
    /// result of `source_run_id` onto `base_sha`. Every commit in
    /// `base_sha..replay_sha` then counts as this Ticket's work, and no other's.
    ///
    /// Returns `false` when this exact replay is already registered. The Run's
    /// receipt is checked again here, in the same transaction.
    pub fn register_ticket_replay(
        &self,
        ticket_id: &str,
        source_run_id: &str,
        source_sha: &str,
        base_sha: &str,
        replay_sha: &str,
    ) -> Result<bool> {
        for sha in [source_sha, base_sha, replay_sha] {
            ensure(
                sha.len() == 40
                    && sha
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "a replay needs full commit ids",
            )?;
        }
        ensure(
            replay_sha != source_sha && replay_sha != base_sha && source_sha != base_sha,
            "a replay must create a new commit",
        )?;
        let [ticket, run, source, base, replay] =
            [ticket_id, source_run_id, source_sha, base_sha, replay_sha].map(str::to_owned);
        self.write(move |db| {
            let verified: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs r
                   JOIN tickets t ON t.id = r.ticket_id AND t.status = 'active'
                   JOIN results res ON res.attempt_id = r.accepted_attempt_id AND res.accepted = 1
                   WHERE r.id = ?1 AND r.ticket_id = ?2 AND r.result_sha = ?3
                     AND r.status = 'done' AND r.result_source = 'agent' AND r.detail IS NULL
                     AND json_extract(res.payload_json, '$.sha') = r.result_sha)",
                params![run, ticket, source],
                |r| r.get(0),
            )?;
            // Another Ticket's own commit can never become this Ticket's.
            let claimed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE result_sha = ?1 AND ticket_id != ?2
                     UNION ALL SELECT 1 FROM pr_gate_fix_commits WHERE sha = ?1 AND ticket_id != ?2)",
                params![replay, ticket],
                |r| r.get(0),
            )?;
            if !verified || claimed {
                return Err(Error::ConflictError);
            }
            let inserted = db.execute(
                "INSERT INTO ticket_replay_commits(replay_sha, ticket_id, source_run_id, source_sha, base_sha, recorded_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(replay_sha) DO NOTHING",
                params![replay, ticket, run, source, base, now(db)?],
            )?;
            if inserted == 1 {
                return Ok(true);
            }
            let same: bool = db.query_row(
                "SELECT ticket_id = ?2 AND source_sha = ?3 AND base_sha = ?4
                 FROM ticket_replay_commits WHERE replay_sha = ?1",
                params![replay, ticket, source, base],
                |r| r.get(0),
            )?;
            if same {
                Ok(false)
            } else {
                Err(Error::ConflictError)
            }
        })
    }

    /// Takes back a registration whose branch could not be created.
    pub fn remove_ticket_replay(&self, ticket_id: &str, replay_sha: &str) -> Result<()> {
        let (ticket, replay) = (ticket_id.to_owned(), replay_sha.to_owned());
        self.write(move |db| {
            db.execute(
                "DELETE FROM ticket_replay_commits WHERE ticket_id = ?1 AND replay_sha = ?2",
                params![ticket, replay],
            )?;
            Ok(())
        })
    }

    /// Every replay registered for `ticket_id`, oldest first.
    pub fn ticket_replays(&self, ticket_id: &str) -> Result<Vec<TicketReplay>> {
        let ticket = ticket_id.to_owned();
        self.read(move |db| {
            let mut stmt = db.prepare(
                "SELECT ticket_id, source_run_id, source_sha, base_sha, replay_sha, recorded_at
                 FROM ticket_replay_commits WHERE ticket_id = ?1 ORDER BY rowid",
            )?;
            let rows = stmt
                .query_map([&ticket], |r| {
                    Ok(TicketReplay {
                        ticket_id: r.get(0)?,
                        source_run_id: r.get(1)?,
                        source_sha: r.get(2)?,
                        base_sha: r.get(3)?,
                        replay_sha: r.get(4)?,
                        recorded_at: r.get(5)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn other_ticket_for_result_sha(
        &self,
        sha: &str,
        ticket_id: &str,
    ) -> Result<Option<String>> {
        let (sha, ticket_id) = (sha.to_owned(), ticket_id.to_owned());
        self.read(move |db| {
            let other: Option<String> = db
                .query_row(
                    "SELECT ticket_id FROM runs WHERE result_sha=?1 AND ticket_id!=?2 LIMIT 1",
                    params![sha, ticket_id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(other)
        })
    }

    pub fn job_branch_host_checks_setting(&self, repo_cwd: &str) -> Result<Option<bool>> {
        let raw = repo_cwd.to_owned();
        let canonical = std::fs::canonicalize(repo_cwd)
            .ok()
            .and_then(|p| p.to_str().map(str::to_owned))
            .unwrap_or_else(|| raw.clone());
        self.read(move |db| {
            let enabled: Option<i64> = db
                .query_row(
                    "SELECT job_branch_host_checks_enabled FROM project_settings
                     WHERE (repo_cwd=?1 OR repo_cwd=?2) AND host_checks_unset=0
                     ORDER BY CASE WHEN repo_cwd=?1 THEN 0 ELSE 1 END LIMIT 1",
                    params![canonical, raw],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(enabled.map(|v| v != 0))
        })
    }

    /// Test-only / convenience helper; the gate reads `job_branch_host_checks_setting` plus `sandbox_available`.
    pub fn job_branch_host_checks_enabled(&self, repo_cwd: &str) -> Result<bool> {
        self.job_branch_host_checks_enabled_with_probe(repo_cwd, host_check_sandbox_available)
    }

    pub fn job_branch_host_checks_enabled_with_probe(
        &self,
        repo_cwd: &str,
        sandbox_probe: impl FnOnce() -> bool,
    ) -> Result<bool> {
        Ok(self
            .job_branch_host_checks_setting(repo_cwd)?
            .unwrap_or_else(sandbox_probe))
    }

    pub fn set_job_branch_host_checks_enabled(
        &self,
        repo_cwd: &str,
        enabled: bool,
    ) -> Result<bool> {
        ensure(!repo_cwd.trim().is_empty(), "repository path is required")?;
        let raw = repo_cwd.to_owned();
        let canonical = std::fs::canonicalize(repo_cwd)
            .ok()
            .and_then(|p| p.to_str().map(str::to_owned))
            .unwrap_or_else(|| raw.clone());
        self.write(move |db| {
            if canonical != raw {
                // The alias row may also hold the project's check list.
                db.execute(
                    "DELETE FROM project_settings WHERE repo_cwd=?1 AND verification_checks_json IS NULL",
                    [&raw],
                )?;
                db.execute(
                    "UPDATE project_settings SET host_checks_unset=1 WHERE repo_cwd=?1",
                    [&raw],
                )?;
            }
            db.execute(
                "INSERT INTO project_settings(repo_cwd, job_branch_host_checks_enabled, updated_at)
                 VALUES(?1, ?2, ?3)
                 ON CONFLICT(repo_cwd) DO UPDATE SET
                   job_branch_host_checks_enabled=excluded.job_branch_host_checks_enabled,
                   host_checks_unset=0,
                   updated_at=excluded.updated_at",
                params![canonical, i64::from(enabled), now(db)?],
            )?;
            Ok(enabled)
        })
    }

    pub fn record_merger_comment(&self, gate_id: &str, sha: &str) -> Result<()> {
        let id = gate_id.to_owned();
        let sha = sha.to_owned();
        self.write(move |db| {
            db.execute(
                "UPDATE pr_gates SET merger_comment_sha=?2 WHERE id=?1",
                params![id, sha],
            )?;
            Ok(())
        })
    }

    pub fn merger_comment_sha(&self, gate_id: &str) -> Result<Option<String>> {
        self.read(|db| {
            db.query_row(
                "SELECT merger_comment_sha FROM pr_gates WHERE id=?1",
                [gate_id],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
    }

    pub fn set_pr_gate_status_unless_terminal(
        &self,
        gate_id: &str,
        status: PrGateStatus,
    ) -> Result<PrGateDto> {
        self.set_pr_gate_status(gate_id, status)
    }

    pub fn record_pr_gate_escalation(
        &self,
        gate_id: &str,
        report: &EscalationReport,
        route: &RouteTarget,
        receipt: &StructuredFailureReceipt,
    ) -> Result<PrGateDto> {
        let id = gate_id.to_owned();
        let receipt = serde_json::to_string(receipt)?;
        let report = serde_json::to_string(report)?;
        let route = serde_json::to_string(route)?;
        self.write(move |db| {
            let (current, armed, _) = gate_state(db, &id)?;
            if matches!(current, PrGateStatus::Escalated | PrGateStatus::Merged | PrGateStatus::Failed) {
                return load_pr_gate(db, &id);
            }
            if armed {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET status='escalated',status_detail=NULL,escalation_report_json=?2,escalation_route_json=?3,failure_receipt_json=?4 WHERE id=?1",
                params![id, report, route, receipt],
            )?;
            publish_pr_gate(db, &id)
        })
    }

    pub fn record_scope_violations(
        &self,
        gate_id: &str,
        violations: Vec<String>,
    ) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            let (current, armed, _) = gate_state(db, &gate_id)?;
            if terminal_gate(current) {
                return load_pr_gate(db, &gate_id);
            }
            if armed || !matches!(current, PrGateStatus::Pending | PrGateStatus::ScopeViolation
                | PrGateStatus::Reviewing | PrGateStatus::ReviseRequested) {
                return Err(Error::ConflictError);
            }
            let status = if violations.is_empty() {
                PrGateStatus::Pending
            } else {
                PrGateStatus::ScopeViolation
            };
            db.execute(
                "UPDATE pr_gates SET scope_violations_json=?2,status=?3,status_detail=NULL WHERE id=?1",
                params![
                    gate_id,
                    serde_json::to_string(&violations)?,
                    enum_value(status)?
                ],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    pub fn record_pr_opened(&self, gate_id: &str, number: u32, url: &str) -> Result<PrGateDto> {
        let (gate_id, url) = (gate_id.to_owned(), url.to_owned());
        self.write(move |db| {
            gate_state(db, &gate_id)?;
            if db.execute(
                "UPDATE pr_gates SET pr_number=?2,pr_url=?3
                 WHERE id=?1 AND (pr_number IS NULL OR pr_number=?2)",
                params![gate_id, number, url],
            )? != 1
            {
                return Err(Error::ConflictError);
            }
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Records the R1-verified candidate for review before publication. Refused while auto-merge is armed.
    pub fn set_pr_head(&self, gate_id: &str, head_sha: &str) -> Result<PrGateDto> {
        ensure(!head_sha.is_empty(), "head sha is required")?;
        let (gate_id, head_sha) = (gate_id.to_owned(), head_sha.to_owned());
        self.write(move |db| {
            let (status, armed, _) = gate_state(db, &gate_id)?;
            if armed || terminal_gate(status) {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET head_sha=?2,
                     approved_at=CASE WHEN head_sha=?2 THEN approved_at END WHERE id=?1",
                params![gate_id, head_sha],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Keep untrusted evidence local, outside approved/revise rows and SSE.
    /// The same write pins it to the reviewing head and stops this gate.
    pub fn reject_pr_review(
        &self,
        gate_id: &str,
        expected_head: &str,
        detail: &str,
        evidence: Value,
        receipt: &StructuredFailureReceipt,
    ) -> Result<PrGateDto> {
        let receipt = serde_json::to_string(receipt)?;
        let (gate_id, expected_head, detail) = (
            gate_id.to_owned(),
            expected_head.to_owned(),
            detail.to_owned(),
        );
        self.write(move |db| {
            let changed = db.execute(
                "UPDATE pr_gates SET status='escalated',status_detail=?3,rejected_review_json=?4,
                     failure_receipt_json=?5
                 WHERE id=?1 AND head_sha=?2 AND status='reviewing' AND auto_merge_armed=0",
                params![
                    gate_id,
                    expected_head,
                    detail,
                    serde_json::to_string(&evidence)?,
                    receipt
                ],
            )?;
            if changed == 0 {
                return load_pr_gate(db, &gate_id);
            }
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Reviews are pinned to the gate's current `head_sha`.
    pub fn record_pr_review(&self, gate_id: &str, input: NewPrReview) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            let (_, _, head) = gate_state(db, &gate_id)?;
            if head != input.reviewed_sha {
                return Err(Error::ConflictError);
            }
            db.execute(
                "INSERT INTO pr_reviews(id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,
                    comments,github_review_id,created_at,coverage_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    new_id('v'),
                    gate_id,
                    enum_value(input.reviewer_vendor)?,
                    input.reviewer_model,
                    input.reviewed_sha,
                    enum_value(input.verdict)?,
                    input.comments,
                    input.github_review_id,
                    now(db)?,
                    input.coverage.map(|v| serde_json::to_string(&v)).transpose().map_err(|_| Error::ConflictError)?
                ],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Complete the local approval's remote receipt, never an earlier round.
    pub fn link_published_review(
        &self,
        gate_id: &str,
        review_id: &str,
        head: &str,
        github_id: i64,
    ) -> Result<PrGateDto> {
        let (gate_id, review_id, head) =
            (gate_id.to_owned(), review_id.to_owned(), head.to_owned());
        self.write(move |db| {
            let (status, _, current) = gate_state(db, &gate_id)?;
            // A job branch is published after its host checks.
            let phase = match load_pr_gate(db, &gate_id)?.kind {
                polyclave_proto::PrGateKind::PerRun => PrGateStatus::Reviewing,
                polyclave_proto::PrGateKind::JobBranch => PrGateStatus::AwaitingChecks,
            };
            if status != phase
                || current != head
                || db.execute(
                    "UPDATE pr_reviews SET github_review_id=?1 WHERE id=?2 AND pr_gate_id=?3
                 AND reviewed_sha=?4 AND verdict='approve' AND github_review_id IS NULL",
                    params![github_id, review_id, gate_id, head],
                )? != 1
            {
                return Err(Error::ConflictError);
            }
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Returns a terminal gate unchanged if another writer settled it first.
    pub fn begin_revise_round(&self, gate_id: &str) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            let (status, armed, _) = gate_state(db, &gate_id)?;
            if matches!(status, PrGateStatus::Escalated | PrGateStatus::Merged | PrGateStatus::Failed) {
                return load_pr_gate(db, &gate_id);
            }
            if armed {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET revise_rounds=revise_rounds+1,status='revise_requested',status_detail=NULL WHERE id=?1",
                [&gate_id],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Reviewers approved this exact SHA; the gate now waits for a person.
    ///
    /// Nothing is armed here, so no merge can happen from this state. The head is
    /// checked inside the write, so a gate whose verified SHA moved is never left
    /// waiting for an approval that was about a different commit.
    /// A terminal gate is returned unchanged if another writer settled it first.
    pub fn await_human_approval(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
    ) -> Result<PrGateDto> {
        self.await_human_approval_with_detail(gate_id, expected_head_sha, None)
    }

    pub fn await_human_approval_with_detail(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        detail: Option<&str>,
    ) -> Result<PrGateDto> {
        const FROM: &[PrGateStatus] = &[PrGateStatus::Approved, PrGateStatus::AwaitingChecks];
        self.await_human_from(gate_id, expected_head_sha, detail, FROM)
    }

    /// The review pipeline's single hand-over to a person, for a path that can
    /// lead nowhere else. Unlike a stop between `approved` and
    /// [`Store::await_human_approval`], a stop around this write leaves either
    /// the review state or the waiting gate. A terminal gate is returned
    /// unchanged. The pipeline comes from `reviewing`, or from
    /// `awaiting_checks` when it resumes; any other status is a conflict.
    pub fn await_human_after_review(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        detail: Option<&str>,
    ) -> Result<PrGateDto> {
        const FROM: &[PrGateStatus] = &[PrGateStatus::Reviewing, PrGateStatus::AwaitingChecks];
        self.await_human_from(gate_id, expected_head_sha, detail, FROM)
    }

    fn await_human_from(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        detail: Option<&str>,
        from: &'static [PrGateStatus],
    ) -> Result<PrGateDto> {
        let (gate_id, expected) = (gate_id.to_owned(), expected_head_sha.to_owned());
        let detail = detail.map(str::to_owned);
        self.write(move |db| {
            let (status, armed, head) = gate_state(db, &gate_id)?;
            if terminal_gate(status) {
                return load_pr_gate(db, &gate_id);
            }
            if armed || head != expected || !from.contains(&status) {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET status='awaiting_human_approval',status_detail=?2 WHERE id=?1",
                params![gate_id, detail],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// An earlier version wrote `approved` just before handing a local gate to
    /// a person. No local approval leaves that status and every approval
    /// receipt sets `approved_at`, so such a gate was interrupted there. It
    /// only returns to the human decision; nothing is delivered. `Ok` means
    /// that this write changed the gate, anything else is a conflict.
    pub fn recover_interrupted_hand_over(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        detail: &str,
    ) -> Result<PrGateDto> {
        let (gate_id, expected) = (gate_id.to_owned(), expected_head_sha.to_owned());
        let detail = detail.to_owned();
        self.write(move |db| {
            let gate = load_pr_gate(db, &gate_id)?;
            let mut reviews = gate
                .reviews
                .iter()
                .filter(|r| r.reviewed_sha == expected)
                .peekable();
            if gate.status != PrGateStatus::Approved
                || gate.head_sha != expected
                || gate.scm_policy != Some(polyclave_proto::ScmPolicy::LocalOnly)
                || gate.approved_at.is_some()
                || gate.merged_sha.is_some()
                || gate.pr_number.is_some()
                || gate.auto_merge_armed
                || !gate.scope_violations.is_empty()
                // The reviewers must still have approved this exact commit.
                || reviews.peek().is_none()
                || reviews.any(|r| r.verdict != ReviewVerdict::Approve)
                // A check that is still running also counts as not passed.
                || gate
                    .host_checks
                    .iter()
                    .any(|c| c.checked_sha == expected && !c.passed)
            {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET status='awaiting_human_approval',status_detail=?2 WHERE id=?1",
                params![gate_id, detail],
            )?;
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Compatibility entry for trusted callers without an authenticated request.
    /// It must never attest to an identified human.
    pub fn approve_pr_gate(&self, gate_id: &str, expected_head_sha: &str) -> Result<PrGateDto> {
        self.approve_pr_gate_by(gate_id, expected_head_sha, ApprovalActor::Internal)
    }

    pub fn approve_pr_gate_from(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        allowed_status: PrGateStatus,
    ) -> Result<PrGateDto> {
        self.approve_pr_gate_in_window(
            gate_id,
            expected_head_sha,
            allowed_status,
            self.gate_action_window()?,
        )
    }

    pub fn approve_pr_gate_in_window(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        allowed_status: PrGateStatus,
        window: GateActionWindow,
    ) -> Result<PrGateDto> {
        let actor = match allowed_status {
            PrGateStatus::AwaitingChecks => ApprovalActor::HostAuto,
            PrGateStatus::AwaitingHumanApproval => ApprovalActor::Internal,
            _ => return Err(Error::ConflictError),
        };
        self.approve_pr_gate_by_in_window(gate_id, expected_head_sha, actor, window)
    }

    pub fn approve_pr_gate_by(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        actor: ApprovalActor,
    ) -> Result<PrGateDto> {
        self.record_gate_approval(
            gate_id,
            expected_head_sha,
            actor,
            ApprovalEffect::Remote,
            None,
        )
    }

    pub fn approve_pr_gate_by_in_window(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        actor: ApprovalActor,
        window: GateActionWindow,
    ) -> Result<PrGateDto> {
        self.record_gate_approval(
            gate_id,
            expected_head_sha,
            actor,
            ApprovalEffect::Remote,
            Some(window),
        )
    }

    /// The approval receipt, the terminal status and the settlement journal are
    /// one write. A stop can therefore not leave a published result that
    /// nothing knows how to settle.
    pub fn record_local_result_published_by(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        actor: ApprovalActor,
        progress: GateSettlement,
    ) -> Result<PrGateDto> {
        self.record_gate_approval(
            gate_id,
            expected_head_sha,
            actor,
            ApprovalEffect::Publish(Box::new(progress)),
            None,
        )
    }

    /// Commit the observed target commit, not the possibly different PR head.
    /// A late receipt cannot settle another revision or replace a previous fact.
    /// Return any settlement hold together with the fact, from the same write.
    pub fn record_remote_merge(
        &self,
        gate: &PrGateDto,
        merged_sha: &str,
        merged_by: Option<&str>,
    ) -> Result<(PrGateDto, Option<&'static str>)> {
        ensure(
            !merged_sha.is_empty() && gate.pr_number.is_some(),
            "missing remote merge proof",
        )?;
        let (gate, sha, actor) = (
            gate.clone(),
            merged_sha.to_owned(),
            merged_by.map(str::to_owned),
        );
        self.write(move |db| {
            let (unapproved, anomaly) = remote_merge_anomaly(db, &gate, actor.as_deref())?;
            let status = if unapproved { "escalated" } else { "merged" };
            let detail =
                anomaly.map(|issue| format!("Merged on GitHub; {issue}; verification required"));
            let changed = db.execute(
                "UPDATE pr_gates SET status=?10,merged_sha=?1,status_detail=?11,merger_anomaly=?12,
                     auto_merge_armed=0,remote_intent=NULL
                 WHERE id=?2 AND head_sha=?3 AND repo_slug=?4 AND pr_number=?5
                    AND base_branch IS ?6 AND status=?7 AND status NOT IN ('merged','failed')
                    AND scm_policy IS ?8 AND scm_policy IS NOT 'local_only'
                    AND merger_login IS ?9 AND merged_sha IS NULL",
                params![
                    sha,
                    gate.id,
                    gate.head_sha,
                    gate.repo_slug,
                    gate.pr_number,
                    gate.base_branch,
                    enum_value(gate.status)?,
                    gate.scm_policy.map(enum_value).transpose()?,
                    gate.merger_login,
                    status,
                    detail,
                    anomaly
                ],
            )?;
            if changed != 1 {
                return Err(Error::ConflictError);
            }
            Ok((publish_pr_gate(db, &gate.id)?, anomaly))
        })
    }

    /// Records human approval and local fast-forward merge result on a `local_only`
    /// job-branch gate. Idempotent when already `Merged` at the same `expected_head_sha`.
    pub fn record_local_job_branch_merged(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        merged_sha: &str,
        detail: &str,
    ) -> Result<PrGateDto> {
        self.record_local_job_branch_merged_by(
            gate_id,
            expected_head_sha,
            merged_sha,
            detail,
            ApprovalActor::Internal,
        )
    }

    pub fn record_local_job_branch_merged_by(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        merged_sha: &str,
        detail: &str,
        actor: ApprovalActor,
    ) -> Result<PrGateDto> {
        ensure(
            !expected_head_sha.is_empty() && !merged_sha.is_empty(),
            "expected head and merged sha are required",
        )?;
        self.record_gate_approval(
            gate_id,
            expected_head_sha,
            actor,
            ApprovalEffect::Merge {
                sha: merged_sha.to_owned(),
                detail: detail.to_owned(),
            },
            None,
        )
    }

    /// Never infer approval from a status alone. Write the exact transition,
    /// persistent receipt and bounded public event in one writer transaction.
    fn record_gate_approval(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        actor: ApprovalActor,
        effect: ApprovalEffect,
        window: Option<GateActionWindow>,
    ) -> Result<PrGateDto> {
        use polyclave_proto::{PrGateKind, ScmPolicy};
        let (id, expected) = (gate_id.to_owned(), expected_head_sha.to_owned());
        let result = self.write(move |db| {
            if let Some(window) = window {
                if !window.open(db)? {
                    return Err(Error::ConflictError);
                }
            }
            let gate = load_pr_gate(db, &id)?;
            if gate.head_sha != expected || gate.auto_merge_armed {
                return Err(Error::ConflictError);
            }
            let local = gate.scm_policy == Some(ScmPolicy::LocalOnly);
            let auto = actor == ApprovalActor::HostAuto;
            if local && (auto || gate.pr_number.is_some()) {
                return Err(Error::ConflictError);
            }
            // A hosted job branch is merged only by a person, and only as a PR.
            if !local
                && gate.kind == PrGateKind::JobBranch
                && (auto || gate.pr_number.is_none())
            {
                return Err(Error::ConflictError);
            }
            let mut journal = None;
            let is_local_job_merge = matches!(effect, ApprovalEffect::Merge { .. });
            let (status, action, detail, merged_sha) = match effect {
                ApprovalEffect::Remote if !local => {
                    if gate.scm_policy == Some(ScmPolicy::DesignatedMerger) {
                        if auto {
                            return Err(Error::ConflictError);
                        }
                        (PrGateStatus::AwaitingMerger, "await_merger", None, None)
                    } else {
                        (PrGateStatus::Approved, "approve", None, None)
                    }
                }
                ApprovalEffect::Publish(progress) if local && gate.kind == PrGateKind::PerRun => {
                    journal = Some(progress);
                    (
                        PrGateStatus::Merged,
                        "result_published",
                        Some(format!("Published polyclave/{} at {expected}; not integrated", gate.run_id)),
                        None,
                    )
                }
                ApprovalEffect::Merge { sha, detail }
                    if local && gate.kind == PrGateKind::JobBranch && sha == expected =>
                {
                    (PrGateStatus::Merged, "local_merge", Some(detail), Some(sha))
                }
                _ => return Err(Error::ConflictError),
            };
            if local && gate.status == PrGateStatus::Merged {
                return Ok(gate);
            }
            if gate.status != actor.required_status() || gate.merged_sha.is_some() {
                return Err(Error::ConflictError);
            }
            // Evidence for the separate tickets never approves their combination.
            if combined_evidence_gap(db, &gate)?.is_some() {
                return Err(Error::ConflictError);
            }
            if is_local_job_merge {
                if let Some(row) = settlement::journal(db, &id)? {
                    row.check(db, &gate)?;
                    if !matches!(row.delivery, Delivery::LocalJob { .. })
                        || merged_sha.as_deref() != Some(expected.as_str())
                        || row.approver.as_ref().is_some_and(|frozen| *frozen != actor)
                    {
                        return Err(Error::ConflictError);
                    }
                }
            }
            let (principal, source, client_kind) = match actor {
                ApprovalActor::HostAuto => ("host:auto".to_owned(), "merge_policy", None),
                ApprovalActor::LocalClient => ("local_client".to_owned(), "local_auth", None),
                ApprovalActor::Internal => ("internal".to_owned(), "internal", None),
                ApprovalActor::Device(device) => {
                    let kind = db.query_row("SELECT client_kind FROM paired_devices WHERE id=?1",
                        [&device], |r| r.get::<_, String>(0))?;
                    (format!("device:{device}"), "paired_device", Some(kind))
                }
            };
            if let Some(row) = &journal {
                row.check(db, &gate)?;
                if !matches!(row.delivery, Delivery::LocalResult { .. })
                    || row.next != SettlementStep::Ticket
                    || settlement::journal(db, &id)?.is_some()
                {
                    return Err(Error::ConflictError);
                }
            }
            let journal = journal.map(|row| serde_json::to_string(&row)).transpose()?;
            // Older per-run gates carry the target only on the originating Run.
            let target = match gate.base_branch {
                Some(branch) => Some(branch),
                None => db.query_row("SELECT base_branch FROM runs WHERE id=?1", [&gate.run_id], |r| r.get(0))?,
            };
            let at = now(db)?;
            let receipt = serde_json::json!({
                "kind": "approval", "actor": principal, "source": source, "client_kind": client_kind,
                "gate_id": id, "gate_kind": gate.kind, "run_id": gate.run_id,
                "repo_slug": gate.repo_slug, "branch": gate.branch, "pr_number": gate.pr_number,
                "base_branch": target, "base_sha": gate.base_sha, "head_sha": expected,
                "scm_policy": gate.scm_policy, "review_mode": gate.review_mode,
                "from_status": gate.status, "status": status, "action": action, "approved_at": at,
            });
            let result_published_sha = (action == "result_published").then_some(expected.as_str());
            let changed = db.execute(
                "UPDATE pr_gates SET status=?2, status_detail=?3, approved_at=?4,
                     merged_sha=?5, result_published_sha=COALESCE(?8, result_published_sha),
                     approval_history_json=json_insert(
                         COALESCE(approval_history_json,'[]'),'$[#]',json(?6)),
                     settlement_json=COALESCE(?9, settlement_json),
                     failure_receipt_json=NULL
                 WHERE id=?1 AND (approval_history_json IS NULL OR json_type(approval_history_json)='array')
                   AND (?7=0 OR remote_intent IS NULL)
                   AND (?9 IS NULL OR merger_anomaly IS NULL)",
                params![id, enum_value(status)?, detail, at, merged_sha, serde_json::to_string(&receipt)?, local, result_published_sha, journal],
            )?;
            if changed != 1 {
                return Err(Error::ConflictError);
            }
            Store::append_change(db, ChangeTopic::PrGate, &id, &receipt)?;
            publish_pr_gate(db, &id)
        });
        self.keep_combination_refusal(gate_id, result)
    }

    /// Crash-safe ledger: commits `auto_merge_armed = 1` *before* the caller
    /// asks GitHub to enable auto-merge.
    ///
    /// The global Pause flag is read inside this same write transaction, so a
    /// Pause that commits just before cannot be missed: the pause flag and the
    /// armed bit are decided by one serialized writer. `Ok(None)` means the host
    /// is paused and nothing was armed, so the caller must not talk to GitHub;
    /// `Err(ConflictError)` still means the head or the gate status moved.
    pub fn arm_auto_merge(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
    ) -> Result<Option<PrGateDto>> {
        let window = match self.gate_action_window() {
            Ok(window) => window,
            Err(Error::ConflictError) => return Ok(None),
            Err(err) => return Err(err),
        };
        self.arm_auto_merge_in_window(gate_id, expected_head_sha, window)
    }

    pub fn arm_auto_merge_in_window(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        window: GateActionWindow,
    ) -> Result<Option<PrGateDto>> {
        let (gate_id, expected) = (gate_id.to_owned(), expected_head_sha.to_owned());
        self.write(move |db| {
            if !window.open(db)? {
                return Ok(None);
            }
            let (status, armed, head) = gate_state(db, &gate_id)?;
            if armed && status == PrGateStatus::AutoMergeArmed && head == expected {
                let disabling: bool = db.query_row(
                    "SELECT remote_intent IS 'disable' FROM pr_gates WHERE id=?1",
                    [&gate_id], |r| r.get(0),
                )?;
                if !disabling {
                    return load_pr_gate(db, &gate_id).map(Some);
                }
            }
            if armed || head != expected || status != PrGateStatus::Approved {
                return Err(Error::ConflictError);
            }
            // The intent is persisted in the same write as the armed bit, so a
            // crash between here and GitHub's answer leaves a record that an
            // enable may be live on the remote.
            db.execute(
                "UPDATE pr_gates SET auto_merge_armed=1,status='auto_merge_armed',status_detail=NULL,remote_intent='enable'
                 WHERE id=?1",
                [&gate_id],
            )?;
            publish_pr_gate(db, &gate_id).map(Some)
        })
    }

    /// GitHub confirmed the arming: the intent is resolved and the gate keeps
    /// `auto_merge_armed = 1`.
    pub fn confirm_auto_merge(&self, gate_id: &str) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            // An enable acknowledgement must never erase a later disable.
            if db.execute(
                "UPDATE pr_gates SET remote_intent=NULL WHERE id=?1 AND auto_merge_armed=1
                 AND status='auto_merge_armed' AND remote_intent='enable'",
                [&gate_id],
            )? == 0
            {
                return load_pr_gate(db, &gate_id);
            }
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Records that the remote was asked to disarm before the call is made, so a
    /// lost answer is never mistaken for a disarm.
    pub fn begin_auto_merge_disable(&self, gate_id: &str) -> Result<PrGateDto> {
        let gate_id = gate_id.to_owned();
        self.write(move |db| {
            if db.execute(
                "UPDATE pr_gates SET remote_intent='disable' WHERE id=?1 AND auto_merge_armed=1
                 AND status='auto_merge_armed' AND remote_intent IS NOT 'disable'",
                [&gate_id],
            )? == 0
            {
                return load_pr_gate(db, &gate_id);
            }
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Clears the ledger once GitHub confirmed auto-merge was disabled (or the
    /// enable call failed), moving the gate to `next`.
    pub fn disarm_auto_merge(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        next: PrGateStatus,
    ) -> Result<PrGateDto> {
        self.disarm(gate_id, expected_head_sha, next, None)
    }

    /// Disarms and escalates, and records why in the same write.
    pub fn disarm_and_escalate(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        receipt: &StructuredFailureReceipt,
    ) -> Result<PrGateDto> {
        self.disarm(
            gate_id,
            expected_head_sha,
            PrGateStatus::Escalated,
            Some(receipt),
        )
    }

    fn disarm(
        &self,
        gate_id: &str,
        expected_head_sha: &str,
        next: PrGateStatus,
        receipt: Option<&StructuredFailureReceipt>,
    ) -> Result<PrGateDto> {
        let receipt = receipt.map(serde_json::to_string).transpose()?;
        ensure(
            matches!(
                next,
                PrGateStatus::Paused
                    | PrGateStatus::AwaitingHumanApproval
                    | PrGateStatus::Escalated
                    | PrGateStatus::Merged
            ),
            "unsupported disarm transition",
        )?;
        let (gate_id, expected) = (gate_id.to_owned(), expected_head_sha.to_owned());
        self.write(move |db| {
            let (status, armed, head) = gate_state(db, &gate_id)?;
            if terminal_gate(status) || !armed {
                return load_pr_gate(db, &gate_id);
            }
            if head != expected || status != PrGateStatus::AutoMergeArmed {
                return Err(Error::ConflictError);
            }
            // A rejected enable cannot settle an outstanding disable.
            if db.execute(
                "UPDATE pr_gates SET auto_merge_armed=0,remote_intent=NULL,status=?2,status_detail=NULL,
                        failure_receipt_json=CASE WHEN ?2='escalated' THEN ?3 ELSE failure_receipt_json END
                    WHERE id=?1 AND (?2!='awaiting_human_approval' OR remote_intent IS NOT 'disable')",
                params![gate_id, enum_value(next)?, receipt],
            )? == 0 {
                return load_pr_gate(db, &gate_id);
            }
            publish_pr_gate(db, &gate_id)
        })
    }

    /// Apply an unmerged PR readback only to the armed candidate and intent
    /// observed before the network call. A late reply cannot reopen a merged
    /// gate or acknowledge a newer disable as an enable.
    pub fn settle_auto_merge_readback(
        &self,
        gate: &PrGateDto,
        intent: Option<&str>,
        enabled: bool,
    ) -> Result<bool> {
        let (gate, intent) = (gate.clone(), intent.map(str::to_owned));
        self.write(move |db| {
            let revoking = intent.as_deref() == Some("disable");
            let status = if enabled {
                if revoking || load_pause(db)?.paused {
                    return Ok(false);
                }
                PrGateStatus::AutoMergeArmed
            } else if revoking {
                PrGateStatus::Paused
            } else {
                PrGateStatus::AwaitingHumanApproval
            };
            let changed = db.execute(
                "UPDATE pr_gates SET auto_merge_armed=?1,remote_intent=NULL,status=?2,status_detail=NULL
                 WHERE id=?3 AND auto_merge_armed=1 AND status='auto_merge_armed'
                   AND remote_intent IS ?4 AND repo_slug=?5 AND pr_number=?6
                   AND head_sha=?7 AND base_sha=?8 AND base_branch IS ?9
                   AND approved_at IS ?10 AND updated_at=?11",
                params![enabled, enum_value(status)?, gate.id, intent, gate.repo_slug,
                        gate.pr_number, gate.head_sha, gate.base_sha, gate.base_branch,
                        gate.approved_at, gate.updated_at],
            )?;
            if changed == 0 {
                return Ok(false);
            }
            publish_pr_gate(db, &gate.id)?;
            Ok(true)
        })
    }

    pub fn settle_stale_auto_merge_disable(&self, gate: &PrGateDto) -> Result<bool> {
        let gate = gate.clone();
        self.write(move |db| {
            let status = if load_pause(db)?.paused {
                PrGateStatus::Paused
            } else {
                PrGateStatus::AwaitingHumanApproval
            };
            let changed = db.execute(
                "UPDATE pr_gates SET auto_merge_armed=0,remote_intent=NULL,status=?1,status_detail=NULL
                 WHERE id=?2 AND auto_merge_armed=1 AND status='auto_merge_armed'
                   AND remote_intent='disable' AND repo_slug=?3 AND pr_number=?4
                   AND head_sha=?5 AND base_sha=?6 AND base_branch IS ?7
                   AND approved_at IS ?8 AND updated_at=?9",
                params![
                    enum_value(status)?,
                    gate.id,
                    gate.repo_slug,
                    gate.pr_number,
                    gate.head_sha,
                    gate.base_sha,
                    gate.base_branch,
                    gate.approved_at,
                    gate.updated_at,
                ],
            )?;
            if changed == 0 {
                return Ok(false);
            }
            publish_pr_gate(db, &gate.id)?;
            Ok(true)
        })
    }

    /// The remote auto-merge operation whose outcome is not confirmed yet.
    /// `Some("enable")` means GitHub may have armed the PR; `Some("disable")`
    /// means it was asked to disarm and the answer never arrived. Either way the
    /// ledger keeps the PR armed until a confirmed remote answer says otherwise.
    pub fn pr_gate_remote_intent(&self, gate_id: &str) -> Result<Option<String>> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            Ok(db
                .query_row(
                    "SELECT remote_intent FROM pr_gates WHERE id=?1",
                    [gate_id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten())
        })
    }

    /// Reads the gate snapshot together with its unconfirmed `remote_intent` in
    /// one transaction so callers can bind a remote readback to the intent
    /// current when the read started.
    pub fn pr_gate_with_remote_intent(&self, gate_id: &str) -> Result<(PrGateDto, Option<String>)> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            let gate = load_pr_gate(db, &gate_id)?;
            let intent = db
                .query_row(
                    "SELECT remote_intent FROM pr_gates WHERE id=?1",
                    [&gate_id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
            Ok((gate, intent))
        })
    }

    /// The head SHA the gate for this PR carries: what a GitHub stand-in, or a
    /// reviewer, should see as the PR's head.
    pub fn pr_gate_head(&self, repo_slug: &str, pr_number: u32) -> Result<Option<String>> {
        let (slug, number) = (repo_slug.to_owned(), pr_number as i64);
        self.read(move |db| {
            Ok(db
                .query_row(
                    "SELECT head_sha FROM pr_gates WHERE repo_slug=?1 AND pr_number=?2
                     ORDER BY created_at DESC, rowid DESC LIMIT 1",
                    params![slug, number],
                    |r| r.get::<_, String>(0),
                )
                .optional()?)
        })
    }

    pub fn pr_gate(&self, gate_id: &str) -> Result<PrGateDto> {
        self.read(|db| load_pr_gate(db, gate_id))
    }

    pub fn list_pr_gates(&self) -> Result<Vec<PrGateDto>> {
        self.read(|db| {
            ids(
                db,
                "SELECT id FROM pr_gates ORDER BY created_at DESC, rowid DESC",
            )?
            .iter()
            .map(|id| load_pr_gate(db, id))
            .collect()
        })
    }

    /// Gates whose auto-merge must be revoked on Pause or reconciled after a crash.
    pub fn armed_pr_gates(&self) -> Result<Vec<PrGateDto>> {
        self.read(|db| {
            ids(
                db,
                "SELECT id FROM pr_gates WHERE auto_merge_armed=1 ORDER BY rowid",
            )?
            .iter()
            .map(|id| load_pr_gate(db, id))
            .collect()
        })
    }

    /// A crash can leave a hosted PR between the approval write and the
    /// registration of a remote operation. These are not armed gates: a
    /// local Pause must never try to revoke something we did not request.
    /// A job branch counts only with the receipt of a person's approval.
    pub fn unregistered_pr_approvals(&self) -> Result<Vec<PrGateDto>> {
        self.read(|db| {
            ids(
                db,
                "SELECT id FROM pr_gates
                 WHERE (kind='per_run' OR approved_at IS NOT NULL)
                   AND scm_policy IS NOT 'local_only' AND pr_number IS NOT NULL
                   AND status='approved' AND auto_merge_armed=0 AND remote_intent IS NULL
                 ORDER BY rowid",
            )?
            .iter()
            .map(|id| load_pr_gate(db, id))
            .collect()
        })
    }

    /// A readback is not a new authorization. Clear the current grant (its
    /// history remains in change_log) only for the exact unregistered approval.
    /// Never undo an intent or merge which won the race while we were reading.
    pub fn recover_unregistered_pr_approval(
        &self,
        gate: &PrGateDto,
        problem: Option<&str>,
    ) -> Result<bool> {
        let (gate, problem) = (gate.clone(), problem.map(str::to_owned));
        self.write(move |db| {
            let (next, detail) = if let Some(problem) = problem.as_deref() {
                (PrGateStatus::Escalated, problem)
            } else if load_pause(db)?.paused {
                (
                    PrGateStatus::Paused,
                    "Approval interrupted; resume and verify the PR before approving again",
                )
            } else {
                (
                    PrGateStatus::AwaitingHumanApproval,
                    "Approval interrupted; verify the PR and approve again",
                )
            };
            let changed = db.execute(
                "UPDATE pr_gates SET status=?1,status_detail=?2,approved_at=NULL
                 WHERE id=?3 AND (kind='per_run' OR approved_at IS NOT NULL)
                   AND scm_policy IS NOT 'local_only'
                   AND status='approved' AND auto_merge_armed=0 AND remote_intent IS NULL
                   AND repo_slug=?4 AND pr_number=?5 AND head_sha=?6
                   AND base_sha=?7 AND base_branch IS ?8 AND approved_at IS ?9 AND updated_at=?10",
                params![
                    enum_value(next)?,
                    detail,
                    gate.id,
                    gate.repo_slug,
                    gate.pr_number,
                    gate.head_sha,
                    gate.base_sha,
                    gate.base_branch,
                    gate.approved_at,
                    gate.updated_at
                ],
            )?;
            if changed == 0 {
                return Ok(false);
            }
            publish_pr_gate(db, &gate.id)?;
            Ok(true)
        })
    }

    // ---- SCM observer cursors ---------------------------------------------

    pub fn scm_cursor(&self, repo_slug: &str, pr_number: u32) -> Result<Option<ScmCursor>> {
        self.read(|db| {
            Ok(db
                .query_row(
                    "SELECT repo_slug,pr_number,last_event_etag,last_check_sha,last_comment_id
                     FROM scm_observer_cursors WHERE repo_slug=?1 AND pr_number=?2",
                    params![repo_slug, pr_number],
                    |r| {
                        Ok(ScmCursor {
                            repo_slug: r.get(0)?,
                            pr_number: r.get(1)?,
                            last_event_etag: r.get(2)?,
                            last_check_sha: r.get(3)?,
                            last_comment_id: r.get(4)?,
                        })
                    },
                )
                .optional()?)
        })
    }

    pub fn save_scm_cursor(&self, cursor: ScmCursor) -> Result<()> {
        ensure(!cursor.repo_slug.is_empty(), "repository is required")?;
        self.write(move |db| {
            db.execute(
                "INSERT INTO scm_observer_cursors(repo_slug,pr_number,last_event_etag,last_check_sha,
                    last_comment_id,updated_at) VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(repo_slug,pr_number) DO UPDATE SET last_event_etag=excluded.last_event_etag,
                    last_check_sha=excluded.last_check_sha,last_comment_id=excluded.last_comment_id,
                    updated_at=excluded.updated_at",
                params![
                    cursor.repo_slug,
                    cursor.pr_number,
                    cursor.last_event_etag,
                    cursor.last_check_sha,
                    cursor.last_comment_id,
                    now(db)?
                ],
            )?;
            Ok(())
        })
    }

    // ---- Global pause -----------------------------------------------------

    /// Must precede any wait on the action lock; paused callers never queue.
    pub fn gate_action_window(&self) -> Result<GateActionWindow> {
        self.read(|db| {
            db.query_row(
                "SELECT COALESCE((SELECT MAX(seq) FROM change_log),0)
                 FROM host_pause_state WHERE singleton=1 AND paused=0",
                [],
                |r| r.get(0).map(GateActionWindow),
            )
            .optional()?
            .ok_or(Error::ConflictError)
        })
    }

    /// The serialized dispatch point for non-arm effects. Call under the gate
    /// lock after preflight, immediately before handing off to Git or SCM. A
    /// later Pause blocks new work, not the result of this admitted operation.
    pub fn authorize_gate_effect(
        &self,
        window: GateActionWindow,
        gate_id: &str,
        expected_head: &str,
        phase: PrGateStatus,
    ) -> Result<()> {
        let (id, expected) = (gate_id.to_owned(), expected_head.to_owned());
        let result = self.write(move |db| {
            let (status, armed, head) = gate_state(db, &id)?;
            if armed || status != phase || head != expected || !window.open(db)? {
                return Err(Error::ConflictError);
            }
            // Local delivery moves a branch before its approval is recorded.
            if combined_evidence_gap(db, &load_pr_gate(db, &id)?)?.is_some() {
                return Err(Error::ConflictError);
            }
            Ok(())
        });
        self.keep_combination_refusal(gate_id, result)
    }

    pub fn pause_state(&self) -> Result<PauseStateDto> {
        self.read(load_pause)
    }

    /// Persists the global Pause flag. Armed gates stay in the ledger until the
    /// caller confirms GitHub revoked them, so a crash mid-pause is retried.
    pub fn set_pause(&self, paused: bool, reason: Option<String>) -> Result<PauseStateDto> {
        self.write(move |db| {
            db.execute(
                "UPDATE host_pause_state SET paused=?1,reason=?2,updated_at=?3 WHERE singleton=1",
                params![paused, reason, now(db)?],
            )?;
            let state = load_pause(db)?;
            Store::append_change(
                db,
                ChangeTopic::Pause,
                "host",
                &serde_json::to_value(&state)?,
            )?;
            Ok(state)
        })
    }

    pub fn run_cleanup_info(&self, run_id: &str) -> Result<Option<RunCleanupInfo>> {
        let run_id = run_id.to_owned();
        self.read(move |db| {
            db.query_row(
                "SELECT id, ticket_id, repo_cwd, mirror_remote, base_branch, base_sha, result_sha, status,
                    EXISTS(SELECT 1 FROM pr_gates g WHERE g.ticket_id=runs.ticket_id AND g.merger_anomaly IS NOT NULL)
                 FROM runs WHERE id=?1",
                [&run_id],
                row_to_run_cleanup_info,
            )
            .optional()
            .map_err(Into::into)
        })
    }

    pub fn runs_for_ticket_cleanup(&self, ticket_id: &str) -> Result<Vec<RunCleanupInfo>> {
        let ticket_id = ticket_id.to_owned();
        self.read(move |db| {
            let mut stmt = db.prepare(
                "SELECT id, ticket_id, repo_cwd, mirror_remote, base_branch, base_sha, result_sha, status,
                    EXISTS(SELECT 1 FROM pr_gates g WHERE g.ticket_id=runs.ticket_id AND g.merger_anomaly IS NOT NULL)
                 FROM runs WHERE ticket_id=?1 ORDER BY created_at ASC, id ASC",
            )?;
            let rows = stmt
                .query_map([&ticket_id], row_to_run_cleanup_info)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn runs_for_repo_cleanup(&self, repo_cwd: &str) -> Result<Vec<RunCleanupInfo>> {
        let variants = repo_cwd_variants(repo_cwd);
        self.read(move |db| {
            let mut stmt = db.prepare(
                "SELECT id, ticket_id, repo_cwd, mirror_remote, base_branch, base_sha, result_sha, status,
                    EXISTS(SELECT 1 FROM pr_gates g WHERE g.ticket_id=runs.ticket_id AND g.merger_anomaly IS NOT NULL)
                 FROM runs WHERE repo_cwd IN (?1, ?2, ?3) ORDER BY created_at ASC, id ASC",
            )?;
            let rows = stmt
                .query_map(
                    params![variants[0], variants[1], variants[2]],
                    row_to_run_cleanup_info,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn distinct_project_repos_for_cleanup(&self) -> Result<Vec<String>> {
        self.read(|db| {
            let mut stmt =
                db.prepare("SELECT DISTINCT repo_cwd FROM runs ORDER BY repo_cwd ASC")?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn has_project_branch_cleanup(&self, repo_cwd: &str) -> Result<bool> {
        let variants = repo_cwd_variants(repo_cwd);
        self.read(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM project_branch_cleanups WHERE repo_cwd IN (?1, ?2, ?3))",
                params![variants[0], variants[1], variants[2]],
                |r| r.get(0),
            )?;
            Ok(exists)
        })
    }

    pub fn record_project_branch_cleanup(&self, repo_cwd: &str, report: &Value) -> Result<bool> {
        ensure(!repo_cwd.trim().is_empty(), "repository path is required")?;
        let variants = repo_cwd_variants(repo_cwd);
        let key = variants[0].clone();
        let report_json = serde_json::to_string(report)?;
        self.write(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM project_branch_cleanups WHERE repo_cwd IN (?1, ?2, ?3))",
                params![variants[0], variants[1], variants[2]],
                |r| r.get(0),
            )?;
            if exists {
                return Ok(false);
            }
            let at = now(db)?;
            db.execute(
                "INSERT INTO project_branch_cleanups(repo_cwd, ran_at, report_json)
                 VALUES(?1, ?2, ?3)",
                params![key, at, report_json],
            )?;
            Ok(true)
        })
    }

    pub fn record_project_mirror_bases_cleanup(
        &self,
        repo_cwd: &str,
        report: &Value,
    ) -> Result<bool> {
        ensure(!repo_cwd.trim().is_empty(), "repository path is required")?;
        let variants = repo_cwd_variants(repo_cwd);
        let report_json = serde_json::to_string(report)?;
        self.write(move |db| {
            let row: Option<(String, String)> = db
                .query_row(
                    "SELECT repo_cwd, report_json FROM project_branch_cleanups
                     WHERE repo_cwd IN (?1, ?2, ?3)
                     ORDER BY CASE WHEN repo_cwd=?1 THEN 0 ELSE 1 END LIMIT 1",
                    params![variants[0], variants[1], variants[2]],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((matched_repo_cwd, existing_raw)) = row else {
                return Ok(false);
            };
            if let Ok(existing_val) = serde_json::from_str::<Value>(&existing_raw) {
                if existing_val
                    .get("mirror_bases_pruned")
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    return Ok(false);
                }
            }
            db.execute(
                "UPDATE project_branch_cleanups SET report_json=?1 WHERE repo_cwd=?2",
                params![report_json, matched_repo_cwd],
            )?;
            Ok(true)
        })
    }

    pub fn project_branch_cleanup_report(
        &self,
        repo_cwd: &str,
    ) -> Result<Option<ProjectBranchCleanupRecord>> {
        let variants = repo_cwd_variants(repo_cwd);
        self.read(move |db| {
            let row: Option<(String, String, String)> = db
                .query_row(
                    "SELECT repo_cwd, ran_at, report_json FROM project_branch_cleanups
                     WHERE repo_cwd IN (?1, ?2, ?3)
                     ORDER BY CASE WHEN repo_cwd=?1 THEN 0 ELSE 1 END LIMIT 1",
                    params![variants[0], variants[1], variants[2]],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            match row {
                Some((repo_cwd, ran_at, raw)) => Ok(Some(ProjectBranchCleanupRecord {
                    repo_cwd,
                    ran_at,
                    report: serde_json::from_str(&raw)?,
                })),
                None => Ok(None),
            }
        })
    }

    pub fn list_project_branch_cleanups(&self) -> Result<Vec<ProjectBranchCleanupRecord>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT repo_cwd, ran_at, report_json FROM project_branch_cleanups ORDER BY ran_at DESC, repo_cwd ASC",
            )?;
            let mut out = Vec::new();
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })? {
                let (repo_cwd, ran_at, raw) = row?;
                out.push(ProjectBranchCleanupRecord {
                    repo_cwd,
                    ran_at,
                    report: serde_json::from_str(&raw)?,
                });
            }
            Ok(out)
        })
    }

    pub fn record_merge_branch_cleanup(
        &self,
        gate_id: &str,
        repo_cwd: &str,
        report: &Value,
    ) -> Result<()> {
        let gate_id = gate_id.to_owned();
        let repo_cwd = repo_cwd.to_owned();
        let report_json = serde_json::to_string(report)?;
        self.write(move |db| {
            let at = now(db)?;
            db.execute(
                "INSERT INTO merge_branch_cleanups(gate_id, repo_cwd, ran_at, report_json)
                 VALUES(?1, ?2, ?3, ?4)
                 ON CONFLICT(gate_id) DO UPDATE SET
                   repo_cwd=excluded.repo_cwd,
                   ran_at=excluded.ran_at,
                   report_json=excluded.report_json",
                params![gate_id, repo_cwd, at, report_json],
            )?;
            Ok(())
        })
    }

    pub fn merge_branch_cleanup_report(&self, gate_id: &str) -> Result<Option<Value>> {
        let gate_id = gate_id.to_owned();
        self.read(move |db| {
            let raw: Option<String> = db
                .query_row(
                    "SELECT report_json FROM merge_branch_cleanups WHERE gate_id=?1",
                    [gate_id],
                    |r| r.get(0),
                )
                .optional()?;
            raw.map(|value| serde_json::from_str(&value).map_err(Into::into))
                .transpose()
        })
    }

    pub fn list_merge_branch_cleanups(&self) -> Result<Vec<MergeBranchCleanupRecord>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT gate_id, repo_cwd, ran_at, report_json FROM merge_branch_cleanups ORDER BY ran_at DESC, gate_id ASC LIMIT 100",
            )?;
            let mut out = Vec::new();
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })? {
                let (gate_id, repo_cwd, ran_at, raw) = row?;
                out.push(MergeBranchCleanupRecord {
                    gate_id,
                    repo_cwd,
                    ran_at,
                    report: serde_json::from_str(&raw)?,
                });
            }
            Ok(out)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunCleanupInfo {
    pub id: String,
    pub ticket_id: String,
    pub repo_cwd: String,
    pub mirror_remote: String,
    pub base_branch: String,
    pub base_sha: String,
    pub result_sha: Option<String>,
    pub status: polyclave_proto::RunStatus,
    /// An unverified designated merge holds the ticket's evidence across restarts.
    #[serde(default)]
    pub merger_verification_pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectBranchCleanupRecord {
    pub repo_cwd: String,
    pub ran_at: String,
    pub report: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MergeBranchCleanupRecord {
    pub gate_id: String,
    pub repo_cwd: String,
    pub ran_at: String,
    pub report: Value,
}

fn row_to_run_cleanup_info(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunCleanupInfo> {
    let raw_status: String = row.get(7)?;
    let status: polyclave_proto::RunStatus = serde_json::from_value(Value::String(raw_status))
        .map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(err))
        })?;
    Ok(RunCleanupInfo {
        id: row.get(0)?,
        ticket_id: row.get(1)?,
        repo_cwd: row.get(2)?,
        mirror_remote: row.get(3)?,
        base_branch: row.get(4)?,
        base_sha: row.get(5)?,
        result_sha: row.get(6)?,
        status,
        merger_verification_pending: row.get(8)?,
    })
}

fn repo_cwd_variants(repo_cwd: &str) -> [String; 3] {
    let raw = repo_cwd.to_owned();
    let canonical_raw = std::fs::canonicalize(repo_cwd)
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| raw.clone());
    let canonical_clean = canonical_raw
        .strip_prefix(r"\\?\")
        .map(str::to_owned)
        .unwrap_or_else(|| canonical_raw.clone());
    [canonical_clean, canonical_raw, raw]
}

/// D19/D50 state that the dispatch transaction reads.
///
/// There is no usage counter: usage is counted from `runs`. `stage_runs` only
/// records, once and in the admission transaction, which stage and account a
/// Run belongs to. An authorization is one row per epoch and the highest epoch
/// is in force, so older decisions stay readable. A project without a row keeps
/// the per-ticket mode.
const STAGE_DISPATCH_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS stage_authorizations (
  repo_cwd         TEXT NOT NULL,
  auth_epoch       INTEGER NOT NULL CHECK (auth_epoch >= 0),
  stage_id         TEXT NOT NULL,
  planned_tasks    INTEGER NOT NULL CHECK (planned_tasks >= 0),
  tickets_json     TEXT NOT NULL,
  cleanup_ticket   TEXT,
  approved_by      TEXT NOT NULL,
  endpoint_reached INTEGER NOT NULL DEFAULT 0 CHECK (endpoint_reached IN (0, 1)),
  revoked          TEXT,
  fault_pause      TEXT,
  user_pause       TEXT,
  audit_json       TEXT NOT NULL DEFAULT '[]',
  created_at       TEXT NOT NULL,
  PRIMARY KEY (repo_cwd, auth_epoch)
);
CREATE TABLE IF NOT EXISTS stage_runs (
  run_id     TEXT PRIMARY KEY REFERENCES runs(id),
  stage_id   TEXT NOT NULL,
  auth_epoch INTEGER NOT NULL,
  account    TEXT NOT NULL CHECK (account IN ('worker', 'review', 'cleanup'))
);
CREATE TABLE IF NOT EXISTS stage_outcome_corrections (
  correction_id TEXT PRIMARY KEY,
  run_id        TEXT NOT NULL UNIQUE REFERENCES runs(id),
  attempt_no    INTEGER NOT NULL,
  from_status   TEXT NOT NULL,
  new_outcome   TEXT NOT NULL CHECK (new_outcome = 'infra_fault'),
  reason        TEXT NOT NULL,
  corrected_by  TEXT NOT NULL,
  created_at    TEXT NOT NULL
);";

/// A dispatch to another node writes no local Run, so the stage accounts cannot
/// see it. While a project is in stage mode such a dispatch is refused instead
/// of going uncounted. Needs `remote_dispatches`, so it runs after all upgrades.
pub(crate) fn upgrade_remote_stage_fence(db: &Connection) -> Result<()> {
    for (name, event, resend) in [
        ("stage_remote_insert", "INSERT", ""),
        (
            "stage_remote_resend",
            "UPDATE OF outcome",
            "OLD.outcome != 'reserved' AND",
        ),
    ] {
        // `Error::from` turns exactly this trigger message into ConflictError.
        db.execute_batch(&format!(
            "CREATE TRIGGER IF NOT EXISTS {name} BEFORE {event} ON remote_dispatches
             WHEN {resend} NEW.outcome = 'reserved' AND EXISTS(
               SELECT 1 FROM sessions s JOIN stage_authorizations a ON a.repo_cwd = s.repo_cwd
               WHERE s.id = NEW.hub_session_id)
             BEGIN SELECT RAISE(ABORT, 'project deletion fence'); END;"
        ))?;
    }
    Ok(())
}

/// Run counts per D19 account. As limits, the caps of the same accounts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct StageAccounts {
    pub worker: u32,
    pub review: u32,
    pub cleanup: u32,
    pub infra_fault: u32,
    pub overall: u32,
}

impl StageAccounts {
    /// The D19 trial limits. `polyclave-hub` tests that they match its own.
    fn limits(planned_tasks: u32) -> Self {
        Self {
            worker: planned_tasks.saturating_add(planned_tasks.div_ceil(2)),
            review: planned_tasks,
            cleanup: 3,
            infra_fault: planned_tasks.div_ceil(5),
            overall: planned_tasks.saturating_mul(5).div_ceil(2),
        }
    }
}

/// The authorization in force, with usage counted from `runs`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct StageDispatchState {
    pub repo_cwd: String,
    pub stage_id: String,
    pub auth_epoch: u64,
    pub planned_tasks: u32,
    pub tickets: Vec<String>,
    pub cleanup_ticket: Option<String>,
    pub endpoint_reached: bool,
    pub revoked: Option<String>,
    pub fault_pause: Option<String>,
    pub user_pause: Option<String>,
    /// Every hold and lift of this epoch, oldest first.
    pub audit: Value,
    pub limits: StageAccounts,
    pub used: StageAccounts,
}

/// Where an admitted Run is charged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageSlot {
    pub stage_id: String,
    pub auth_epoch: u64,
    account: &'static str,
}

impl StageDispatchState {
    fn require_open(&self) -> Result<()> {
        let why = if let Some(reason) = &self.revoked {
            format!("its authorization is revoked: {reason}")
        } else if self.endpoint_reached {
            "its endpoint is reached; the next stage needs user confirmation".into()
        } else if let Some(reason) = &self.user_pause {
            format!("it is paused for a user decision: {reason}")
        } else if let Some(reason) = &self.fault_pause {
            format!("it is paused for a fault: {reason}")
        } else {
            return Ok(());
        };
        Err(self.refuse(&why))
    }

    fn refuse(&self, why: &str) -> Error {
        Error::Refused(format!(
            "stage {} refuses the dispatch: {why}",
            self.stage_id
        ))
    }

    fn account(&self, ticket: Option<&str>, review_only: bool) -> Result<&'static str> {
        let cleanup = ticket.is_some() && ticket == self.cleanup_ticket.as_deref();
        let planned = ticket.is_some_and(|t| self.tickets.iter().any(|known| known == t));
        match (planned || cleanup, review_only) {
            (false, _) => Err(self.refuse("the ticket is outside its approved scope")),
            (true, true) => Ok("review"),
            (true, false) => Ok(if cleanup { "cleanup" } else { "worker" }),
        }
    }

    fn require_available(&self, account: &str) -> Result<()> {
        let (used, limit) = match account {
            "worker" => (self.used.worker, self.limits.worker),
            "review" => (self.used.review, self.limits.review),
            _ => (self.used.cleanup, self.limits.cleanup),
        };
        for (name, used, limit) in [
            (account, used, limit),
            ("overall", self.used.overall, self.limits.overall),
        ] {
            if used >= limit {
                return Err(self.refuse(&format!("its {name} budget of {limit} Runs is exhausted")));
            }
        }
        Ok(())
    }

    fn fault_limit_reached(&self) -> bool {
        self.used.infra_fault > 0 && self.used.infra_fault >= self.limits.infra_fault
    }
}

/// SQL condition: the reservation of Run `r` was returned because it provably
/// never started. `polyclave-core` creates that table on the first release.
fn released_sql(db: &Connection) -> Result<&'static str> {
    Ok(if db.table_exists(None, "run_ticket_releases")? {
        "EXISTS(SELECT 1 FROM run_ticket_releases x WHERE x.run_id=r.id AND x.reacquired_at IS NULL)"
    } else {
        "0"
    })
}

fn stage_usage(db: &Connection, repo: &str, stage: &str) -> Result<StageAccounts> {
    let released = released_sql(db)?;
    let mut stmt = db.prepare(&format!(
        "SELECT CASE WHEN c.run_id IS NULL THEN s.account ELSE 'infra_fault' END, COUNT(*)
         FROM stage_runs s JOIN runs r ON r.id=s.run_id
         LEFT JOIN stage_outcome_corrections c ON c.run_id=s.run_id
         WHERE r.repo_cwd=?1 AND s.stage_id=?2 AND NOT {released} GROUP BY 1"
    ))?;
    let rows = stmt.query_map([repo, stage], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?))
    })?;
    let mut used = StageAccounts::default();
    for row in rows {
        let (account, count) = row?;
        match account.as_str() {
            "worker" => used.worker = count,
            "review" => used.review = count,
            "cleanup" => used.cleanup = count,
            _ => used.infra_fault = count,
        }
        used.overall += count;
    }
    Ok(used)
}

fn load_stage(db: &Connection, repo: &str) -> Result<Option<StageDispatchState>> {
    let state = db
        .query_row(
            "SELECT stage_id,auth_epoch,planned_tasks,tickets_json,cleanup_ticket,endpoint_reached,
                    revoked,fault_pause,user_pause,audit_json
             FROM stage_authorizations WHERE repo_cwd=?1 ORDER BY auth_epoch DESC LIMIT 1",
            [repo],
            |r| {
                let planned_tasks = r.get(2)?;
                Ok(StageDispatchState {
                    repo_cwd: repo.to_owned(),
                    stage_id: r.get(0)?,
                    auth_epoch: r.get(1)?,
                    planned_tasks,
                    tickets: parse_json(r.get(3)?, 3)?,
                    cleanup_ticket: r.get(4)?,
                    endpoint_reached: r.get(5)?,
                    revoked: r.get(6)?,
                    fault_pause: r.get(7)?,
                    user_pause: r.get(8)?,
                    audit: parse_json(r.get(9)?, 9)?,
                    limits: StageAccounts::limits(planned_tasks),
                    used: StageAccounts::default(),
                })
            },
        )
        .optional()?;
    let Some(mut state) = state else {
        return Ok(None);
    };
    state.used = stage_usage(db, repo, &state.stage_id)?;
    Ok(Some(state))
}

/// The spelling under which the project's Runs are recorded. Another spelling
/// would leave the project silently ungated, so an unknown one is an error.
fn stage_repo(db: &Connection, variants: &[String; 3]) -> Result<String> {
    for repo in variants {
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE role='hub' AND repo_cwd=?1)",
            [repo],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(repo.clone());
        }
    }
    Err(Error::NotFound)
}

fn stage_text(value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::Invalid("stage fields must not be blank"));
    }
    Ok(())
}

/// Sets or clears one hold column of the row in force and records it.
fn write_stage_hold(
    db: &Connection,
    state: &StageDispatchState,
    column: &'static str,
    value: Option<&str>,
    by: &str,
) -> Result<()> {
    let endpoint = column == "endpoint_reached";
    let set = endpoint || value.is_some();
    db.execute(
        &format!(
            "UPDATE stage_authorizations SET {column}={},
               audit_json=json_insert(audit_json,'$[#]',
                 json_object('hold',?4,'set',json(?5),'detail',?3,'by',?6,'at',?7))
             WHERE repo_cwd=?1 AND auth_epoch=?2",
            if endpoint { "1" } else { "?3" }
        ),
        params![
            state.repo_cwd,
            state.auth_epoch,
            value,
            column,
            set.to_string(),
            by,
            now(db)?
        ],
    )?;
    Ok(())
}

/// Stage admission. The associated functions take the connection of the
/// caller's transaction, so the check and the Run it allows commit together.
impl Store {
    /// Checks authorization, holds, scope and budget for one new Run. `None`
    /// means the project is not in stage mode. `expected` is the stage and epoch
    /// the caller decided under; any other one in force refuses.
    pub fn check_stage_dispatch(
        db: &Connection,
        repo: &str,
        ticket: Option<&str>,
        review_only: bool,
        expected: Option<(&str, u64)>,
    ) -> Result<Option<StageSlot>> {
        let Some(state) = load_stage(db, repo)? else {
            return match expected {
                Some(_) => Err(Error::Refused("the project has no authorized stage".into())),
                None => Ok(None),
            };
        };
        if expected.is_some_and(|e| e != (state.stage_id.as_str(), state.auth_epoch)) {
            return Err(state.refuse(&format!(
                "the request was made under another authorization than epoch {}",
                state.auth_epoch
            )));
        }
        state.require_open()?;
        let account = state.account(ticket, review_only)?;
        state.require_available(account)?;
        Ok(Some(StageSlot {
            stage_id: state.stage_id,
            auth_epoch: state.auth_epoch,
            account,
        }))
    }

    /// Attributes a just inserted Run. Call it in the same transaction.
    pub fn record_stage_run(db: &Connection, run_id: &str, slot: &StageSlot) -> Result<()> {
        db.execute(
            "INSERT INTO stage_runs(run_id,stage_id,auth_epoch,account) VALUES(?1,?2,?3,?4)",
            params![run_id, slot.stage_id, slot.auth_epoch, slot.account],
        )?;
        Ok(())
    }

    /// Rechecks before an existing Run starts a new process: a hold, a renewed
    /// scope or the next stage may have arrived since its admission. A Run whose
    /// reservation was returned needs a free slot again.
    pub fn check_stage_activation(db: &Connection, run_id: &str) -> Result<()> {
        let released = released_sql(db)?;
        let (repo, ticket, pending, released) = db.query_row(
            &format!(
                "SELECT repo_cwd,ticket_id,status='pending',{released} FROM runs r WHERE id=?1"
            ),
            [run_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            },
        )?;
        let Some(state) = load_stage(db, &repo)? else {
            return Ok(());
        };
        state.require_open()?;
        let link = db
            .query_row(
                "SELECT stage_id,auth_epoch,account FROM stage_runs WHERE run_id=?1",
                [run_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u64>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        // A Run from before stage mode has no account; only the holds apply.
        let Some((stage, epoch, account)) = link else {
            return Ok(());
        };
        if stage != state.stage_id || (pending && epoch != state.auth_epoch) {
            return Err(state.refuse("the Run was admitted under another authorization"));
        }
        state.account(Some(&ticket), account == "review")?;
        if released {
            state.require_available(&account)?;
        }
        Ok(())
    }

    /// The caller must have verified that `approved_by` is the user's decision.
    /// `auth_epoch` must be above the one in force. For the same stage this
    /// renews scope and size, ends a revocation and keeps every charge, the
    /// endpoint and both pauses. Another stage may only follow a reached
    /// endpoint with nothing in flight, and a stage ID never gets a second budget.
    #[allow(clippy::too_many_arguments)]
    pub fn authorize_stage(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        planned_tasks: u32,
        tickets: &[String],
        cleanup_ticket: Option<&str>,
        approved_by: &str,
    ) -> Result<StageDispatchState> {
        stage_text(stage_id)?;
        stage_text(approved_by)?;
        for ticket in tickets.iter().map(String::as_str).chain(cleanup_ticket) {
            stage_text(ticket)?;
        }
        if i64::try_from(auth_epoch).is_err() {
            return Err(Error::Invalid("auth_epoch is out of range"));
        }
        if cleanup_ticket.is_some_and(|c| tickets.iter().any(|t| t == c)) {
            return Err(Error::Invalid("the cleanup ticket cannot be a planned one"));
        }
        let variants = repo_cwd_variants(repo_cwd);
        let (stage, by) = (stage_id.to_owned(), approved_by.to_owned());
        let (tickets, cleanup) = (tickets.to_vec(), cleanup_ticket.map(str::to_owned));
        self.write(move |db| {
            let repo = stage_repo(db, &variants)?;
            let current = load_stage(db, &repo)?;
            let mut holds = (false, None, None);
            if let Some(current) = &current {
                if auth_epoch <= current.auth_epoch {
                    return Err(Error::ConflictError);
                }
                if current.stage_id == stage {
                    // One cleanup ticket per stage, and no planned ticket may
                    // move to that account to gain Runs.
                    let moved = cleanup
                        .as_ref()
                        .is_some_and(|c| current.tickets.contains(c));
                    if moved
                        || (current.cleanup_ticket.is_some() && current.cleanup_ticket != cleanup)
                    {
                        return Err(Error::ConflictError);
                    }
                    holds = (
                        current.endpoint_reached,
                        current.fault_pause.clone(),
                        current.user_pause.clone(),
                    );
                } else {
                    let blocked: bool = db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM stage_authorizations
                                       WHERE repo_cwd=?1 AND stage_id=?2)
                             OR EXISTS(SELECT 1 FROM stage_runs s JOIN runs r ON r.id=s.run_id
                                       WHERE r.repo_cwd=?1 AND r.status IN ('pending','running'))",
                        [&repo, &stage],
                        |r| r.get(0),
                    )?;
                    if blocked
                        || !current.endpoint_reached
                        || current.revoked.is_some()
                        || current.fault_pause.is_some()
                        || current.user_pause.is_some()
                    {
                        return Err(Error::ConflictError);
                    }
                }
            }
            db.execute(
                "INSERT INTO stage_authorizations(repo_cwd,auth_epoch,stage_id,planned_tasks,
                    tickets_json,cleanup_ticket,approved_by,endpoint_reached,fault_pause,user_pause,
                    created_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    repo,
                    auth_epoch,
                    stage,
                    planned_tasks,
                    serde_json::to_string(&tickets)?,
                    cleanup,
                    by,
                    holds.0,
                    holds.1,
                    holds.2,
                    now(db)?
                ],
            )?;
            load_stage(db, &repo)?.ok_or(Error::NotFound)
        })
    }

    pub fn stage_dispatch_state(&self, repo_cwd: &str) -> Result<Option<StageDispatchState>> {
        let variants = repo_cwd_variants(repo_cwd);
        self.read(move |db| load_stage(db, &stage_repo(db, &variants)?))
    }

    /// Stops at the authorized endpoint. Runs already executing may finish.
    pub fn reach_stage_endpoint(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        by: &str,
    ) -> Result<StageDispatchState> {
        self.change_stage_hold(repo_cwd, stage_id, auth_epoch, "endpoint_reached", None, by)
    }

    pub fn pause_stage_for_fault(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        reason: &str,
        by: &str,
    ) -> Result<StageDispatchState> {
        stage_text(reason)?;
        self.change_stage_hold(
            repo_cwd,
            stage_id,
            auth_epoch,
            "fault_pause",
            Some(reason),
            by,
        )
    }

    pub fn pause_stage_for_user(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        reason: &str,
        by: &str,
    ) -> Result<StageDispatchState> {
        stage_text(reason)?;
        self.change_stage_hold(
            repo_cwd,
            stage_id,
            auth_epoch,
            "user_pause",
            Some(reason),
            by,
        )
    }

    /// Withdraws the authorization. Only [`Store::authorize_stage`] with a newer
    /// epoch ends this.
    pub fn revoke_stage(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        reason: &str,
        by: &str,
    ) -> Result<StageDispatchState> {
        stage_text(reason)?;
        self.change_stage_hold(repo_cwd, stage_id, auth_epoch, "revoked", Some(reason), by)
    }

    /// Lifts the fault pause only. Refused while the fault account is full.
    pub fn resume_stage_fault(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        approved_by: &str,
    ) -> Result<StageDispatchState> {
        self.change_stage_hold(
            repo_cwd,
            stage_id,
            auth_epoch,
            "fault_pause",
            None,
            approved_by,
        )
    }

    /// Lifts the user-decision pause only.
    pub fn resume_stage_user(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        approved_by: &str,
    ) -> Result<StageDispatchState> {
        self.change_stage_hold(
            repo_cwd,
            stage_id,
            auth_epoch,
            "user_pause",
            None,
            approved_by,
        )
    }

    /// The stage and epoch keep a late message of an earlier one from acting.
    /// Repeating a hold keeps its first reason.
    fn change_stage_hold(
        &self,
        repo_cwd: &str,
        stage_id: &str,
        auth_epoch: u64,
        column: &'static str,
        value: Option<&str>,
        by: &str,
    ) -> Result<StageDispatchState> {
        stage_text(by)?;
        let variants = repo_cwd_variants(repo_cwd);
        let (stage, by) = (stage_id.to_owned(), by.to_owned());
        let value = value.map(str::to_owned);
        self.write(move |db| {
            let repo = stage_repo(db, &variants)?;
            let state = load_stage(db, &repo)?.ok_or(Error::NotFound)?;
            if state.stage_id != stage || state.auth_epoch != auth_epoch {
                return Err(Error::ConflictError);
            }
            let (held, setting) = match column {
                "endpoint_reached" => (state.endpoint_reached, true),
                "revoked" => (state.revoked.is_some(), true),
                "fault_pause" => (state.fault_pause.is_some(), value.is_some()),
                _ => (state.user_pause.is_some(), value.is_some()),
            };
            if held == setting {
                return Ok(state);
            }
            if column == "fault_pause" && !setting && state.fault_limit_reached() {
                return Err(Error::Refused(format!(
                    "stage {stage} still has {} of {} infrastructure faults",
                    state.used.infra_fault, state.limits.infra_fault
                )));
            }
            write_stage_hold(db, &state, column, value.as_deref(), &by)?;
            load_stage(db, &repo)?.ok_or(Error::NotFound)
        })
    }

    /// Moves the charge of a Run that ended without a result to the
    /// infrastructure account, and pauses its stage when that account is full.
    /// The Run row keeps its status. Returns `false` for a replay of
    /// `correction_id`; the same ID with other facts is a conflict.
    pub fn correct_stage_outcome(
        &self,
        correction_id: &str,
        run_id: &str,
        attempt_no: u32,
        new_outcome: &str,
        reason: &str,
        corrected_by: &str,
    ) -> Result<bool> {
        for text in [correction_id, reason, corrected_by] {
            stage_text(text)?;
        }
        if new_outcome != "infra_fault" {
            return Err(Error::Invalid(
                "only infra_fault can be a corrected outcome",
            ));
        }
        let [id, run, reason, by] =
            [correction_id, run_id, reason, corrected_by].map(str::to_owned);
        self.write(move |db| {
            let saved = db
                .query_row(
                    "SELECT run_id,attempt_no,reason,corrected_by FROM stage_outcome_corrections
                     WHERE correction_id=?1",
                    [&id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, u32>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    },
                )
                .optional()?;
            if let Some(saved) = saved {
                return if saved == (run, attempt_no, reason, by) {
                    Ok(false)
                } else {
                    Err(Error::ConflictError)
                };
            }
            // A returned reservation has no charge to move, and a Run with a
            // result did not fail.
            let released = released_sql(db)?;
            let (repo, stage, status) = db
                .query_row(
                    &format!(
                        "SELECT r.repo_cwd,s.stage_id,r.status
                         FROM runs r JOIN stage_runs s ON s.run_id=r.id
                         WHERE r.id=?1 AND r.current_attempt=?2 AND r.current_attempt>0
                           AND r.status IN ('failed','interrupted','needs_review')
                           AND r.result_sha IS NULL AND NOT {released}"
                    ),
                    params![run, attempt_no],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
                .ok_or(Error::ConflictError)?;
            // UNIQUE(run_id) refuses a second correction of the same Run.
            db.execute(
                "INSERT INTO stage_outcome_corrections(correction_id,run_id,attempt_no,from_status,
                    new_outcome,reason,corrected_by,created_at)
                 VALUES(?1,?2,?3,?4,'infra_fault',?5,?6,?7)",
                params![id, run, attempt_no, status, reason, by, now(db)?],
            )?;
            if let Some(state) = load_stage(db, &repo)? {
                if state.stage_id == stage
                    && state.fault_pause.is_none()
                    && state.fault_limit_reached()
                {
                    let detail = format!(
                        "{} of {} infrastructure faults",
                        state.used.infra_fault, state.limits.infra_fault
                    );
                    write_stage_hold(db, &state, "fault_pause", Some(&detail), &by)?;
                }
            }
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polyclave_proto::{PrGateKind, PrGateStatus};

    fn seed_run(store: &Store, ticket_id: &str, run_id: &str, repo_cwd: &str) {
        let ticket_id = ticket_id.to_owned();
        let run_id = run_id.to_owned();
        let repo_cwd = repo_cwd.to_owned();
        store
            .write(move |db| {
                let worker_id = format!("w-{run_id}");
                db.execute(
                    "INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','P','codex_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub',?1,'p','default','now')",
                    [&repo_cwd],
                )?;
                db.execute(
                    "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,'Worker','worker',?2,'p','default','now')",
                    params![worker_id, repo_cwd],
                )?;
                db.execute(
                    "INSERT OR IGNORE INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES(?1,'hub',?2,'Job','{}','explicit_user',4,1,'active','now','now')",
                    params![ticket_id, repo_cwd],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES(?1,?2,'hub',?3,?1,?4,'codex','do work','/mirror','main','base','done','now','now')",
                    params![run_id, ticket_id, worker_id, repo_cwd],
                )?;
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn designated_merger_hold_is_bound_to_the_receipt_and_shared_by_ticket_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger")).unwrap();
        let repo = dir.path().to_str().unwrap();
        seed_run(&store, "t1", "r1", repo);
        seed_run(&store, "t1", "r2", repo);
        seed_run(&store, "t2", "r3", repo);
        let gate = store
            .create_pr_gate_with_policy(
                NewPrGate {
                    run_id: "r1".into(),
                    repo_slug: "org/repo".into(),
                    branch: "feature".into(),
                    base_sha: "base".into(),
                    head_sha: "a".repeat(40),
                    touched_paths: vec![],
                },
                None,
                Some(polyclave_proto::ScmPolicy::DesignatedMerger),
                Some("alice".into()),
            )
            .unwrap();
        store
            .record_pr_opened(&gate.id, 42, "https://example.invalid/pr/42")
            .unwrap();
        store
            .record_merger_comment(&gate.id, &gate.head_sha)
            .unwrap();
        let gate = store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingMerger)
            .unwrap();
        let mut stale = gate.clone();
        stale.merger_login = Some("bob".into());
        let sha = "b".repeat(40);
        assert!(matches!(
            store.record_remote_merge(&stale, &sha, Some("bob")),
            Err(Error::ConflictError)
        ));
        assert_eq!(store.pr_gate(&gate.id).unwrap().merged_sha, None);
        let (merged, hold) = store.record_remote_merge(&gate, &sha, Some("bob")).unwrap();
        assert!(hold.is_some());
        assert_eq!(merged.merged_sha.as_deref(), Some(sha.as_str()));
        assert!(store
            .record_remote_merge(&gate, &sha, Some("alice"))
            .is_err());
        assert!(store.auto_close_ticket_if_settled("t1").unwrap().is_none());
        assert!(store
            .runs_for_ticket_cleanup("t1")
            .unwrap()
            .iter()
            .all(|r| r.merger_verification_pending));
        assert!(
            !store
                .run_cleanup_info("r3")
                .unwrap()
                .unwrap()
                .merger_verification_pending
        );
    }

    #[test]
    fn job_branch_gate_enforces_single_active_per_job_branch_and_records_checks() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("state.sqlite")).unwrap();
        seed_run(&store, "t1", "r1", "/tmp/repo-a");
        seed_run(&store, "t1", "r2", "/tmp/repo-a");

        let gate = store
            .create_job_branch_pr_gate(
                NewJobBranchPrGate {
                    run_id: "r1".into(),
                    ticket_id: "t1".into(),
                    repo_slug: "local/repo-a".into(),
                    job_branch: "lead/gate-local".into(),
                    base_branch: "main".into(),
                    base_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                    head_sha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
                    touched_paths: vec!["src/**".into()],
                },
                Some("daily_heterogeneous".into()),
                Some(polyclave_proto::ScmPolicy::LocalOnly),
                None,
            )
            .unwrap();
        assert_eq!(gate.kind, PrGateKind::JobBranch);
        assert_eq!(gate.job_branch.as_deref(), Some("lead/gate-local"));

        // Second active job-branch gate on the same job branch is refused.
        let second = store.create_job_branch_pr_gate(
            NewJobBranchPrGate {
                run_id: "r2".into(),
                ticket_id: "t1".into(),
                repo_slug: "local/repo-a".into(),
                job_branch: "lead/gate-local".into(),
                base_branch: "main".into(),
                base_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                head_sha: "cccccccccccccccccccccccccccccccccccccccc".into(),
                touched_paths: vec!["src/**".into()],
            },
            None,
            None,
            None,
        );
        assert!(matches!(second, Err(Error::ConflictError)));

        // The unique partial index also rejects direct SQL insertion of a second active gate.
        let raw_dup = store.write(|db| {
            db.execute(
                "INSERT INTO pr_gates(id,run_id,ticket_id,kind,job_branch,repo_slug,branch,base_sha,head_sha,status,created_at,updated_at)
                 VALUES('g-dup','r2','t1','job_branch','lead/gate-local','local/repo-a','lead/gate-local','a','c','pending','now','now')",
                [],
            )?;
            Ok(())
        });
        assert!(matches!(raw_dup, Err(Error::ConflictError)));

        // Record bounded host check output.
        let long_out = "x".repeat(10_000);
        let checked = store
            .record_pr_gate_check(
                &gate.id,
                NewPrGateCheck {
                    checked_sha: gate.head_sha.clone(),
                    command: "cargo test".into(),
                    exit_status: 1,
                    output: long_out,
                    passed: false,
                    skipped: false,
                },
            )
            .unwrap();
        assert_eq!(checked.host_checks.len(), 1);
        assert_eq!(checked.host_checks[0].command, "cargo test");
        assert_eq!(checked.host_checks[0].exit_status, 1);
        assert!(!checked.host_checks[0].passed);
        assert!(!checked.host_checks[0].skipped);
        assert!(checked.host_checks[0].output.contains("[output truncated]"));
        assert!(checked.host_checks[0].output.len() < 8300);

        // Once terminal (escalated), a new job-branch gate for the same job branch is allowed.
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::Escalated)
            .unwrap();
        let reopened = store
            .create_job_branch_pr_gate(
                NewJobBranchPrGate {
                    run_id: "r2".into(),
                    ticket_id: "t1".into(),
                    repo_slug: "local/repo-a".into(),
                    job_branch: "lead/gate-local".into(),
                    base_branch: "main".into(),
                    base_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                    head_sha: "cccccccccccccccccccccccccccccccccccccccc".into(),
                    touched_paths: vec!["src/**".into()],
                },
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!(reopened.kind, PrGateKind::JobBranch);
        assert!(store
            .active_job_branch_gate("t1", "lead/gate-local")
            .unwrap()
            .is_some());
    }

    #[test]
    fn pre_job_b_pr_gates_upgrade_preserves_rows_fks_indexes_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        let store = Store::open(&path).unwrap();
        seed_run(&store, "t1", "r1", "/tmp/repo-a");
        seed_run(&store, "t1", "r2", "/tmp/repo-a");
        drop(store);

        // Replace `pr_gates`, `pr_reviews`, and drop Job-B objects to simulate a live
        // pre-job-B ledger (including an older status CHECK that triggers `rebuild_pr_gates`).
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE IF EXISTS pr_gate_checks;
             DROP TABLE IF EXISTS pr_reviews;
             DROP TABLE IF EXISTS pr_gates;
             CREATE TABLE pr_gates (
               id                    TEXT PRIMARY KEY,
               run_id                TEXT NOT NULL REFERENCES runs(id),
               ticket_id             TEXT NOT NULL REFERENCES tickets(id),
               repo_slug             TEXT NOT NULL,
               branch                TEXT NOT NULL,
               base_sha              TEXT NOT NULL,
               head_sha              TEXT NOT NULL,
               pr_number             INTEGER,
               pr_url                TEXT,
               status                TEXT NOT NULL CHECK (status IN ('pending', 'scope_violation', 'reviewing', 'revise_requested',
                                       'awaiting_human_approval', 'awaiting_merger', 'approved', 'auto_merge_armed', 'merged', 'escalated', 'paused', 'failed')),
               touched_paths_json    TEXT NOT NULL DEFAULT '[]',
               scope_violations_json TEXT NOT NULL DEFAULT '[]',
               revise_rounds         INTEGER NOT NULL DEFAULT 0 CHECK (revise_rounds >= 0),
               auto_merge_armed      INTEGER NOT NULL DEFAULT 0 CHECK (auto_merge_armed IN (0, 1)),
               remote_intent         TEXT CHECK (remote_intent IN ('enable', 'disable')),
               created_at            TEXT NOT NULL,
               updated_at            TEXT NOT NULL,
               review_mode           TEXT,
               scm_policy            TEXT,
               merger_login          TEXT,
               merger_comment_sha    TEXT,
               status_detail         TEXT,
               escalation_report_json TEXT,
               escalation_route_json TEXT
             );
             CREATE INDEX pr_gates_armed ON pr_gates(auto_merge_armed) WHERE auto_merge_armed = 1;
             CREATE TABLE pr_reviews (
               id                TEXT PRIMARY KEY,
               pr_gate_id        TEXT NOT NULL REFERENCES pr_gates(id),
               reviewer_vendor   TEXT NOT NULL CHECK (reviewer_vendor IN ('codex', 'claude', 'agy', 'dsh', 'mcode')),
               reviewer_model    TEXT NOT NULL,
               reviewed_sha      TEXT NOT NULL,
               verdict           TEXT NOT NULL CHECK (verdict IN ('approve', 'revise')),
               comments          TEXT NOT NULL,
               github_review_id  INTEGER,
               created_at        TEXT NOT NULL,
               coverage_json     TEXT
             );
             INSERT INTO pr_gates(id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,pr_number,pr_url,status,
                 touched_paths_json,scope_violations_json,revise_rounds,auto_merge_armed,remote_intent,created_at,updated_at,
                 review_mode,scm_policy,merger_login,merger_comment_sha,status_detail,escalation_report_json,escalation_route_json)
             VALUES
               ('g-old-1','r1','t1','org/repo','feat/one','base1','head1',42,'https://example.invalid/pr/42','merged',
                '[\"src/**\"]','[]',1,0,NULL,'2026-01-01T00:00:00.000Z','2026-01-01T00:05:00.000Z',
                'daily_heterogeneous','designated_merger','merger-bot','head1','merged ok',NULL,NULL),
               ('g-old-2','r2','t1','org/repo','feat/two','base2','head2',43,'https://example.invalid/pr/43','failed',
                '[\"src/a.rs\"]','[\"outside.rs\"]',2,0,'disable','2026-01-02T00:00:00.000Z','2026-01-02T00:05:00.000Z',
                'token_saver_blind','strict',NULL,NULL,'check failed',
                '{\"what_happened\":\"x\",\"why\":\"y\",\"options\":[],\"recommendation\":\"z\",\"author_model_vendor\":\"openai\",\"author_model\":\"gpt-5\",\"generated_by\":\"host\"}',
                '{\"Hub\":{\"session_id\":\"hub\"}}');
             INSERT INTO pr_reviews(id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,github_review_id,created_at,coverage_json)
             VALUES
               ('v-old-1','g-old-1','claude','claude-sonnet-4-6','head1','approve','VERDICT: APPROVE',9001,'2026-01-01T00:02:00.000Z',
                '{\"base_sha\":\"base1\",\"head_sha\":\"head1\",\"chunks\":[],\"excluded\":[],\"total_files\":1}');
             PRAGMA foreign_keys = ON;",
        )
        .unwrap();
        drop(db);

        // Run upgrade twice via Store::open (plus direct upgrade call) and verify everything survives.
        let store1 = Store::open(&path).unwrap();
        let g1_first = store1.pr_gate("g-old-1").unwrap();
        let g2_first = store1.pr_gate("g-old-2").unwrap();
        drop(store1);

        let store2 = Store::open(&path).unwrap();
        let g1_second = store2.pr_gate("g-old-1").unwrap();
        let g2_second = store2.pr_gate("g-old-2").unwrap();
        assert_eq!(g1_first, g1_second);
        assert_eq!(g2_first, g2_second);

        assert_eq!(g1_second.kind, PrGateKind::PerRun);
        assert_eq!(g1_second.job_branch, None);
        assert_eq!(g1_second.base_branch, None);
        assert_eq!(g1_second.approved_at, None);
        assert_eq!(g1_second.merged_sha, None);
        assert_eq!(g1_second.pr_number, Some(42));
        assert_eq!(
            g1_second.pr_url.as_deref(),
            Some("https://example.invalid/pr/42")
        );
        assert_eq!(g1_second.status, PrGateStatus::Merged);
        assert_eq!(g1_second.merger_login.as_deref(), Some("merger-bot"));
        assert_eq!(g1_second.status_detail.as_deref(), Some("merged ok"));
        assert_eq!(g1_second.reviews.len(), 1);
        assert_eq!(g1_second.reviews[0].id, "v-old-1");
        assert_eq!(g1_second.reviews[0].github_review_id, Some(9001));

        assert_eq!(g2_second.status, PrGateStatus::Failed);
        assert_eq!(g2_second.revise_rounds, 2);
        assert_eq!(g2_second.scope_violations, vec!["outside.rs".to_owned()]);
        assert_eq!(g2_second.status_detail.as_deref(), Some("check failed"));

        // Verify foreign keys, indexes, and idempotent second upgrade().
        store2
            .read(|db| {
                let fk_issues: i64 =
                    db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                        r.get(0)
                    })?;
                assert_eq!(fk_issues, 0);
                for index in [
                    "pr_gates_armed",
                    "pr_gates_active_job_branch",
                    "pr_gate_checks_by_gate",
                ] {
                    let exists: bool = db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1)",
                        [index],
                        |r| r.get(0),
                    )?;
                    assert!(exists, "missing index {index} after rebuild");
                }
                Ok(())
            })
            .unwrap();

        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        upgrade(&db).unwrap();
        drop(db);

        // Unique partial index enforces at most one active job-branch gate.
        store2
            .create_job_branch_pr_gate(
                NewJobBranchPrGate {
                    run_id: "r1".into(),
                    ticket_id: "t1".into(),
                    repo_slug: "org/repo".into(),
                    job_branch: "lead/mig".into(),
                    base_branch: "main".into(),
                    base_sha: "base1".into(),
                    head_sha: "head1".into(),
                    touched_paths: vec!["src/**".into()],
                },
                None,
                None,
                None,
            )
            .unwrap();
        let dup = store2.write(|db| {
            db.execute(
                "INSERT INTO pr_gates(id,run_id,ticket_id,kind,job_branch,repo_slug,branch,base_sha,head_sha,status,created_at,updated_at)
                 VALUES('g-dup-mig','r2','t1','job_branch','lead/mig','org/repo','lead/mig','b','h','pending','now','now')",
                [],
            )?;
            Ok(())
        });
        assert!(matches!(dup, Err(Error::ConflictError)));
    }

    #[test]
    fn sandbox_probe_and_default_host_checks_setting_agree() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("probe.sqlite")).unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let repo_str = repo.to_str().unwrap();

        // Missing binary returns false.
        assert!(!probe_sandbox_exec(
            &dir.path().join("no-such-sandbox-exec")
        ));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let fail_bin = dir.path().join("fail-sandbox");
            std::fs::write(&fail_bin, "#!/bin/sh\nexit 71\n").unwrap();
            std::fs::set_permissions(&fail_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!probe_sandbox_exec(&fail_bin));

            let ok_bin = dir.path().join("ok-sandbox");
            std::fs::write(&ok_bin, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&ok_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(probe_sandbox_exec(&ok_bin));
        }

        // Unconfigured repository follows the probe result; explicit setting overrides it.
        assert!(!store
            .job_branch_host_checks_enabled_with_probe(repo_str, || false)
            .unwrap());
        assert!(store
            .job_branch_host_checks_enabled_with_probe(repo_str, || true)
            .unwrap());

        store
            .set_job_branch_host_checks_enabled(repo_str, false)
            .unwrap();
        assert!(!store
            .job_branch_host_checks_enabled_with_probe(repo_str, || true)
            .unwrap());

        store
            .set_job_branch_host_checks_enabled(repo_str, true)
            .unwrap();
        assert!(store
            .job_branch_host_checks_enabled_with_probe(repo_str, || false)
            .unwrap());
    }

    #[test]
    fn pr_gate_check_skipped_flag_round_trips_migrates_and_stays_distinct_from_passes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("checks-skipped.sqlite");
        let store = Store::open(&path).unwrap();
        seed_run(&store, "t1", "r1", "/tmp/repo-skip");
        let gate = store
            .create_job_branch_pr_gate(
                NewJobBranchPrGate {
                    run_id: "r1".into(),
                    ticket_id: "t1".into(),
                    repo_slug: "local/repo-skip".into(),
                    job_branch: "lead/skip-flag".into(),
                    base_branch: "main".into(),
                    base_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                    head_sha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
                    touched_paths: vec!["src/**".into()],
                },
                None,
                None,
                None,
            )
            .unwrap();

        store
            .record_pr_gate_check(
                &gate.id,
                NewPrGateCheck {
                    checked_sha: gate.head_sha.clone(),
                    command: "cargo fmt --all -- --check".into(),
                    exit_status: 0,
                    output: "skipped: custom linter note".into(),
                    passed: true,
                    skipped: false,
                },
            )
            .unwrap();
        let updated = store
            .record_pr_gate_check(
                &gate.id,
                NewPrGateCheck {
                    checked_sha: gate.head_sha.clone(),
                    command: "cargo test --locked --workspace".into(),
                    exit_status: 0,
                    output: "skipped: left to the host gate and CI".into(),
                    passed: true,
                    skipped: true,
                },
            )
            .unwrap();
        assert_eq!(updated.host_checks.len(), 2);
        assert!(!updated.host_checks[0].skipped);
        assert!(updated.host_checks[0].passed);
        assert!(updated.host_checks[1].skipped);
        assert!(updated.host_checks[1].passed);

        // `finished_passed_pr_gate_checks` only treats non-skipped passes as finished passes.
        assert_eq!(
            store
                .finished_passed_pr_gate_checks(&gate.id, &gate.head_sha)
                .unwrap(),
            vec!["cargo fmt --all -- --check".to_owned()]
        );
        drop(store);

        // Simulate an older `pr_gate_checks` table without the `skipped` column, containing an old row.
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE pr_gate_checks;
             CREATE TABLE pr_gate_checks (
               id          TEXT PRIMARY KEY,
               pr_gate_id  TEXT NOT NULL REFERENCES pr_gates(id),
               checked_sha TEXT NOT NULL,
               command     TEXT NOT NULL,
               exit_status INTEGER NOT NULL,
               output      TEXT NOT NULL,
               passed      INTEGER NOT NULL CHECK (passed IN (0, 1)),
               status      TEXT NOT NULL DEFAULT 'finished' CHECK (status IN ('running', 'finished')),
               recorded_at TEXT NOT NULL
             );",
        )
        .unwrap();
        db.execute(
            "INSERT INTO pr_gate_checks(id,pr_gate_id,checked_sha,command,exit_status,output,passed,status,recorded_at)
             VALUES('k-legacy', ?1, ?2, 'legacy-check', 0, 'skipped: legacy output', 1, 'finished', 'now')",
            params![gate.id, gate.head_sha],
        )
        .unwrap();
        drop(db);

        let reopened = Store::open(&path).unwrap();
        let migrated = reopened.pr_gate(&gate.id).unwrap();
        assert_eq!(migrated.host_checks.len(), 1);
        assert_eq!(migrated.host_checks[0].command, "legacy-check");
        assert!(migrated.host_checks[0].passed);
        assert!(
            !migrated.host_checks[0].skipped,
            "existing migrated rows must default skipped=false"
        );
        let counts: [Option<u32>; 3] = Connection::open(&path)
            .unwrap()
            .query_row(
                "SELECT tests_passed,tests_failed,tests_ignored FROM pr_gate_checks
                 WHERE id='k-legacy'",
                [],
                |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]),
            )
            .unwrap();
        assert_eq!(counts, [None; 3], "unknown counts must not read as zero");
        let after_skip = reopened
            .record_pr_gate_check(
                &gate.id,
                NewPrGateCheck {
                    checked_sha: gate.head_sha.clone(),
                    command: "skipped-after-upgrade".into(),
                    exit_status: 0,
                    output: "skipped: left to the host gate and CI".into(),
                    passed: true,
                    skipped: true,
                },
            )
            .unwrap();
        assert_eq!(after_skip.host_checks.len(), 2);
        assert!(!after_skip.host_checks[0].skipped);
        assert!(after_skip.host_checks[1].skipped);
        assert_eq!(
            reopened
                .finished_passed_pr_gate_checks(&gate.id, &gate.head_sha)
                .unwrap(),
            vec!["legacy-check".to_owned()]
        );
    }

    #[test]
    fn startup_warmup_caches_definitive_results_and_retries_transient_errors() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for (first, expected_calls) in [(Some(true), 1), (None, 2)] {
            let cache = CachedSandboxProbe::new();
            let calls = AtomicUsize::new(0);
            let probe = || match calls.fetch_add(1, Ordering::SeqCst) {
                0 => first,
                _ => Some(true),
            };
            assert_eq!(cache.get_or_probe(probe), first.unwrap_or(false));
            assert!(cache.get_or_probe(probe));
            assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
        }
    }

    #[test]
    fn transient_sandbox_probe_failure_is_not_cached_while_definitive_results_are() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("probe-seq.sqlite")).unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let repo_str = repo.to_str().unwrap();

        // Injectable sequence: transient error (None) then success (Some(true)).
        let cache = CachedSandboxProbe::new();
        let calls = AtomicUsize::new(0);
        let outcomes = [None, Some(true)];
        let next_probe = || {
            let idx = calls.fetch_add(1, Ordering::SeqCst);
            outcomes[idx]
        };

        assert!(!store
            .job_branch_host_checks_enabled_with_probe(repo_str, || cache.get_or_probe(next_probe))
            .unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Second call re-probes because the transient error was not cached, then caches true.
        assert!(store
            .job_branch_host_checks_enabled_with_probe(repo_str, || cache.get_or_probe(next_probe))
            .unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Subsequent call uses the cached definitive result without re-probing.
        assert!(store
            .job_branch_host_checks_enabled_with_probe(repo_str, || cache.get_or_probe(next_probe))
            .unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // A definitive false result (e.g. NotFound or non-zero exit) IS cached.
        let fail_cache = CachedSandboxProbe::new();
        let fail_calls = AtomicUsize::new(0);
        let fail_outcomes = [Some(false), Some(true)];
        assert!(!fail_cache.get_or_probe(|| {
            let idx = fail_calls.fetch_add(1, Ordering::SeqCst);
            fail_outcomes[idx]
        }));
        assert!(!fail_cache.get_or_probe(|| {
            let idx = fail_calls.fetch_add(1, Ordering::SeqCst);
            fail_outcomes[idx]
        }));
        assert_eq!(fail_calls.load(Ordering::SeqCst), 1);

        // Outcome classification: NotFound and non-zero exit are definitive Some(false);
        // non-NotFound spawn errors (e.g. PermissionDenied on a non-executable directory) are None.
        assert_eq!(
            probe_sandbox_exec_outcome(&dir.path().join("no-such-sandbox-exec")),
            Some(false)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let unexec_dir = dir.path().join("not-executable");
            std::fs::create_dir_all(&unexec_dir).unwrap();
            assert_eq!(probe_sandbox_exec_outcome(&unexec_dir), None);

            let fail_bin = dir.path().join("fail-sandbox");
            std::fs::write(&fail_bin, "#!/bin/sh\nexit 71\n").unwrap();
            std::fs::set_permissions(&fail_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(probe_sandbox_exec_outcome(&fail_bin), Some(false));

            let ok_bin = dir.path().join("ok-sandbox");
            std::fs::write(&ok_bin, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&ok_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(probe_sandbox_exec_outcome(&ok_bin), Some(true));
        }
    }

    #[test]
    fn branch_cleanup_records_run_once_per_project_and_load_run_cleanup_info() {
        let dir = tempfile::tempdir().unwrap();
        let repo_dir = dir.path().join("project");
        std::fs::create_dir_all(&repo_dir).unwrap();
        let repo_str = repo_dir.to_str().unwrap().to_owned();

        let store = Store::open(dir.path().join("state.sqlite")).unwrap();
        seed_run(&store, "t1", "r1", &repo_str);
        seed_run(&store, "t1", "r2", &repo_str);

        assert!(!store.has_project_branch_cleanup(&repo_str).unwrap());
        let first_report = serde_json::json!({ "deleted": ["r1"], "kept": ["r2"] });
        assert!(store
            .record_project_branch_cleanup(&repo_str, &first_report)
            .unwrap());
        assert!(store.has_project_branch_cleanup(&repo_str).unwrap());

        // Second recording for the same project is refused (one-time) and preserves the first report.
        let second_report = serde_json::json!({ "deleted": ["other"], "kept": [] });
        assert!(!store
            .record_project_branch_cleanup(&repo_str, &second_report)
            .unwrap());
        let loaded = store
            .project_branch_cleanup_report(&repo_str)
            .unwrap()
            .unwrap();
        assert_eq!(loaded.report, first_report);

        // Merge cleanup reports and run lookups round-trip.
        store
            .record_merge_branch_cleanup(
                "g1",
                &repo_str,
                &serde_json::json!({ "deleted": ["polyclave/r1"], "kept": [] }),
            )
            .unwrap();
        assert_eq!(store.list_merge_branch_cleanups().unwrap().len(), 1);
        assert_eq!(store.runs_for_ticket_cleanup("t1").unwrap().len(), 2);
        assert_eq!(store.runs_for_repo_cleanup(&repo_str).unwrap().len(), 2);
        assert_eq!(store.run_cleanup_info("r1").unwrap().unwrap().id, "r1");
        assert_eq!(store.distinct_project_repos_for_cleanup().unwrap().len(), 1);
    }

    #[test]
    fn mirror_bases_cleanup_records_once_on_existing_project_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let repo_dir = dir.path().join("project");
        std::fs::create_dir_all(&repo_dir).unwrap();
        let repo_str = repo_dir.to_str().unwrap().to_owned();

        let store = Store::open(dir.path().join("state.sqlite")).unwrap();
        let c1_report = serde_json::json!({ "deleted": [], "kept": [], "errors": [] });
        assert!(store
            .record_project_branch_cleanup(&repo_str, &c1_report)
            .unwrap());

        let c2_report = serde_json::json!({
            "deleted": [{ "repo_kind": "mirror", "run_id": "r1", "ref_name": "refs/bases/r1", "old_sha": "a".repeat(40), "reason": "run failed" }],
            "kept": [],
            "errors": [],
            "mirror_bases_pruned": true
        });
        assert!(store
            .record_project_mirror_bases_cleanup(&repo_str, &c2_report)
            .unwrap());
        assert!(!store
            .record_project_mirror_bases_cleanup(&repo_str, &c2_report)
            .unwrap());

        let loaded = store
            .project_branch_cleanup_report(&repo_str)
            .unwrap()
            .unwrap();
        assert_eq!(loaded.report, c2_report);
    }
}
