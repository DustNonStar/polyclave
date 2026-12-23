//! Additive schema step for the Attempt ledger and review report verdict parsing.
use crate::{decode_enum, Result, Store};
use polyclave_proto::{AttemptStatus, EndReason};
use rusqlite::{params, Connection, OptionalExtension};

#[derive(Clone, Debug, Default)]
pub struct RunReportDetails {
    pub review_only: bool,
    pub attempt_status: Option<AttemptStatus>,
    pub end_reason: Option<EndReason>,
    pub report_text: Option<String>,
    pub review_verdict: Option<String>,
    pub turn_tokens: Vec<String>,
}

fn ensure_column(db: &Connection, table: &str, col: &str, ddl: &str) -> Result<()> {
    let present: bool = db.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name=?1)"),
        [col],
        |r| r.get(0),
    )?;
    if !present {
        db.execute_batch(ddl)?;
    }
    Ok(())
}

/// Records the commit a revision Attempt was branched from, plus review-only
/// run/report columns.
///
/// `NULL` in `from_sha` means the Attempt started at the Run's immutable
/// baseline, which is what every pre-revision Attempt means. A PR-gate revision
/// records the prior Attempt's R1-verified SHA here, so the new Attempt
/// continues that work while the Run's own `base_sha` (the reviewed baseline)
/// never moves.
///
/// Additive and idempotent, checked against the live schema, so `user_version`
/// stays 10.
pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    ensure_column(
        db,
        "attempts",
        "from_sha",
        "ALTER TABLE attempts ADD COLUMN from_sha TEXT;",
    )?;
    ensure_column(
        db,
        "attempts",
        "report_text",
        "ALTER TABLE attempts ADD COLUMN report_text TEXT;",
    )?;
    ensure_column(
        db,
        "attempts",
        "review_verdict",
        "ALTER TABLE attempts ADD COLUMN review_verdict TEXT;",
    )?;
    ensure_column(
        db,
        "runs",
        "review_only",
        "ALTER TABLE runs ADD COLUMN review_only INTEGER NOT NULL DEFAULT 0 CHECK (review_only IN (0, 1));",
    )?;
    Ok(())
}

fn strip_markdown_wrappers(mut s: &str) -> &str {
    loop {
        let next = s.trim().trim_matches(['*', '_', '`']).trim();
        if next.len() == s.len() {
            return next;
        }
        s = next;
    }
}

fn parse_verdict_line(line: &str) -> Option<Option<&'static str>> {
    let stripped = strip_markdown_wrappers(line.trim().trim_start_matches(['#', '-', '>', ' ']));
    let (label, raw_value) = stripped.split_once(':')?;
    if !strip_markdown_wrappers(label).eq_ignore_ascii_case("verdict") {
        return None;
    }
    let value = strip_markdown_wrappers(raw_value)
        .trim_end_matches(['.', '!'])
        .trim();
    let value = strip_markdown_wrappers(value);
    let normalized = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    let parsed = match normalized.as_str() {
        "APPROVE" => Some("APPROVE"),
        "APPROVE WITH NITS" => Some("APPROVE WITH NITS"),
        "REQUEST CHANGES" => Some("REQUEST CHANGES"),
        _ => None,
    };
    Some(parsed)
}

fn step_markdown_fence(active: &mut Option<(char, usize)>, line: &str) -> bool {
    let trimmed = line.trim_start();
    if let Some((ch, len)) = *active {
        let run = trimmed.bytes().take_while(|&b| b == ch as u8).count();
        if run >= len && trimmed[run..].trim().is_empty() {
            *active = None;
        }
        return false;
    }
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        let ch = trimmed.chars().next().expect("non-empty fence prefix");
        let len = trimmed.bytes().take_while(|&b| b == ch as u8).count();
        let info = &trimmed[len..];
        if len >= 3 && (ch == '~' || !info.contains('`')) {
            *active = Some((ch, len));
            return false;
        }
    }
    true
}

/// Parses a review verdict (`APPROVE`, `APPROVE WITH NITS`, or
/// `REQUEST CHANGES`) from the last non-fenced line in the report starting with
/// `VERDICT:` (after trimming).
pub fn parse_review_report_verdict(report: &str) -> Option<&'static str> {
    let mut active_fence = None;
    let mut last_verdict = None;
    for line in report.lines() {
        if !step_markdown_fence(&mut active_fence, line) {
            continue;
        }
        if let Some(parsed) = parse_verdict_line(line) {
            last_verdict = Some(parsed);
        }
    }
    last_verdict.flatten()
}

/// Whether a line outside code fences is exactly `label: value`.
pub(crate) fn report_states(report: &str, label: &str, value: &str) -> bool {
    let mut active_fence = None;
    report.lines().any(|line| {
        step_markdown_fence(&mut active_fence, line)
            && line
                .trim()
                .split_once(':')
                .is_some_and(|(l, v)| l == label && v.trim() == value)
    })
}

impl Store {
    /// The commit this Attempt was branched from: the revision base, or `None`
    /// for an Attempt that started at the Run's baseline.
    pub fn attempt_from_sha(&self, attempt_id: i64) -> Result<Option<String>> {
        self.read(move |db| {
            Ok(db.query_row(
                "SELECT from_sha FROM attempts WHERE id=?1",
                [attempt_id],
                |r| r.get::<_, Option<String>>(0),
            )?)
        })
    }

    /// Reads the host-stored Run review flag, current Attempt status/report/verdict,
    /// latest non-consult end reason, and turn tokens for redaction.
    pub fn run_report_details(&self, run_id: &str, attempt_no: u32) -> Result<RunReportDetails> {
        let run_id = run_id.to_owned();
        self.read(move |db| {
            let review_only: bool = db
                .query_row(
                    "SELECT COALESCE(review_only,0) FROM runs WHERE id=?1",
                    [&run_id],
                    |r| r.get::<_, bool>(0),
                )
                .optional()?
                .unwrap_or(false);
            let attempt_row: Option<(i64, String, Option<String>, Option<String>)> =
                if attempt_no > 0 {
                    db.query_row(
                        "SELECT id, status, report_text, review_verdict
                         FROM attempts WHERE run_id=?1 AND attempt_no=?2",
                        params![run_id, attempt_no],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?
                } else {
                    None
                };
            let (attempt_id, attempt_status, attempt_report, review_verdict) = match attempt_row {
                Some((aid, status, report, verdict)) => (
                    Some(aid),
                    Some(decode_enum::<AttemptStatus>(&status)?),
                    report,
                    verdict,
                ),
                None => (None, None, None, None),
            };
            let end_reason: Option<EndReason> = match (attempt_id, attempt_status) {
                (_, Some(AttemptStatus::Running | AttemptStatus::Prepared)) | (None, _) => None,
                (Some(aid), _) => db
                    .query_row(
                        "SELECT end_reason FROM turns
                         WHERE attempt_id=?1 AND mode!='consult'
                         ORDER BY id DESC LIMIT 1",
                        [aid],
                        |r| r.get::<_, Option<String>>(0),
                    )
                    .optional()?
                    .flatten()
                    .as_deref()
                    .map(decode_enum)
                    .transpose()?,
            };
            let fallback_report: Option<String> = match (attempt_id, &attempt_report) {
                (Some(aid), None) => db
                    .query_row(
                        "SELECT json_extract(payload_json,'$.report')
                         FROM results WHERE attempt_id=?1 AND accepted=1
                         ORDER BY id DESC LIMIT 1",
                        [aid],
                        |r| r.get::<_, Option<String>>(0),
                    )
                    .optional()?
                    .flatten(),
                _ => None,
            };
            let mut stmt = db.prepare("SELECT mcp_token FROM turns WHERE run_id=?1")?;
            let turn_tokens = stmt
                .query_map([&run_id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(RunReportDetails {
                review_only,
                attempt_status,
                end_reason,
                report_text: attempt_report.or(fallback_report),
                review_verdict,
                turn_tokens,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_last_verdict_line_anywhere_and_rejects_unknown_or_missing() {
        assert_eq!(
            parse_review_report_verdict("Findings\nVERDICT: APPROVE"),
            Some("APPROVE")
        );
        assert_eq!(
            parse_review_report_verdict("Findings\nVERDICT: APPROVE WITH NITS\n\n"),
            Some("APPROVE WITH NITS")
        );
        assert_eq!(
            parse_review_report_verdict("Findings\nVERDICT: REQUEST CHANGES"),
            Some("REQUEST CHANGES")
        );
        assert_eq!(
            parse_review_report_verdict("- **Verdict:** **approve with nits.**"),
            Some("APPROVE WITH NITS")
        );
        assert_eq!(
            parse_review_report_verdict("## Verdict:   request   changes"),
            Some("REQUEST CHANGES")
        );
        assert_eq!(
            parse_review_report_verdict(
                "VERDICT: REQUEST CHANGES\n\n1. Missing caller check at foo.rs:12\n2. Unbounded loop at bar.rs:40"
            ),
            Some("REQUEST CHANGES")
        );
        assert_eq!(
            parse_review_report_verdict(
                "VERDICT: APPROVE\nInitial notes\nVERDICT: REQUEST CHANGES\n1. Fix bug"
            ),
            Some("REQUEST CHANGES")
        );
        assert_eq!(
            parse_review_report_verdict("VERDICT: APPROVE\nVERDICT: MAYBE"),
            None
        );
        assert_eq!(
            parse_review_report_verdict("VERDICT: APPROVE WITH CONDITION"),
            None
        );
        assert_eq!(parse_review_report_verdict("VERDICT: MAYBE"), None);
        assert_eq!(
            parse_review_report_verdict("1. Finding without a verdict line\n2. Another note"),
            None
        );
        assert_eq!(parse_review_report_verdict("   \n\t "), None);
    }

    #[test]
    fn ignores_verdict_lines_inside_fenced_code_blocks() {
        let fenced_only = concat!(
            "Template:\n",
            "```markdown\n",
            "## Callers\n",
            "## Safety constraints\n",
            "## Frequency claims\n",
            "VERDICT: APPROVE\n",
            "```\n",
            "No real verdict outside.\n"
        );
        assert_eq!(parse_review_report_verdict(fenced_only), None);

        let tilde_fenced_with_real_verdict = concat!(
            "~~~markdown\n",
            "VERDICT: APPROVE\n",
            "~~~\n",
            "Actual finding.\n",
            "VERDICT: REQUEST CHANGES\n"
        );
        assert_eq!(
            parse_review_report_verdict(tilde_fenced_with_real_verdict),
            Some("REQUEST CHANGES")
        );

        let nested_fence = concat!(
            "````\n",
            "```\n",
            "VERDICT: APPROVE\n",
            "```\n",
            "VERDICT: APPROVE WITH NITS\n",
            "````\n",
            "VERDICT: REQUEST CHANGES\n"
        );
        assert_eq!(
            parse_review_report_verdict(nested_fence),
            Some("REQUEST CHANGES")
        );

        let unclosed_fence = "VERDICT: APPROVE\n```\nVERDICT: REQUEST CHANGES\n";
        assert_eq!(parse_review_report_verdict(unclosed_fence), Some("APPROVE"));
    }

    #[test]
    fn upgrade_adds_review_columns_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("db")).unwrap();
        store
            .read(|db| {
                for (table, col) in [
                    ("runs", "review_only"),
                    ("attempts", "from_sha"),
                    ("attempts", "report_text"),
                    ("attempts", "review_verdict"),
                ] {
                    let exists: bool = db.query_row(
                        &format!(
                            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name=?1)"
                        ),
                        [col],
                        |r| r.get(0),
                    )?;
                    assert!(exists, "missing {table}.{col}");
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn upgrade_migrates_pre_change_schema_and_enforces_review_only_check() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("prechange.db");

        let mut removed = 0usize;
        let pre_schema: String = include_str!("schema.sql")
            .lines()
            .filter(|line| {
                let drop = ["from_sha", "report_text", "review_verdict", "review_only"]
                    .iter()
                    .any(|col| line.contains(col));
                if drop {
                    removed += 1;
                }
                !drop
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            removed, 4,
            "expected to strip the 4 new columns from schema.sql"
        );

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            conn.pragma_update(None, "foreign_keys", "ON").unwrap();
            conn.execute_batch(&pre_schema).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','Test','codex_cli','[]','now');
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub','/repo','p','default','now'),
                       ('w1','W1','worker','/repo','p','default','now');
                 INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                 VALUES('t1','hub','/repo','T','{}','explicit_user','active','now','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                 VALUES('r-pre','t1','hub','w1','req-pre','/repo','codex','work','/m','main','base','done',1,'now','now');
                 INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(1,'r-pre',1,'agent/r-pre/a1','/wt','completed','now','now');",
            )
            .unwrap();
            let has_review_only: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('runs') WHERE name='review_only')",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(!has_review_only);
        }

        let store = Store::open(&db_path).unwrap();
        let details = store.run_report_details("r-pre", 1).unwrap();
        assert!(!details.review_only);
        assert_eq!(details.report_text, None);
        assert_eq!(details.review_verdict, None);

        let default_val: i64 = store
            .read(|db| {
                Ok(
                    db.query_row("SELECT review_only FROM runs WHERE id='r-pre'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(default_val, 0);

        let check_err = store
            .write(|db| {
                db.execute("UPDATE runs SET review_only = 2 WHERE id = 'r-pre'", [])?;
                Ok(())
            })
            .unwrap_err();
        assert!(
            matches!(check_err, crate::Error::Sql(_)),
            "expected CHECK constraint Sql error, got {check_err:?}"
        );
    }

    #[test]
    fn running_attempt_clears_stale_end_reason_from_earlier_turn() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("db.sqlite")).unwrap();
        store
            .write(|db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','Test','codex_cli','[]','now');
                     INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub','/repo','p','default','now'),
                           ('w1','W1','worker','/repo','p','default','now');
                     INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                     VALUES('t1','hub','/repo','T','{}','explicit_user','active','now','now');
                     INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                     VALUES('r-run','t1','hub','w1','req-run','/repo','codex','work','/m','main','base','running',1,'now','now');
                     INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(1,'r-run',1,'agent/r-run/a1','/wt','running','now');
                     INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,started_at,ended_at)
                     VALUES(1,'w1','r-run',1,'start','completed','authorized','h','b','tok-1','exit','now','now'),
                           (2,'w1','r-run',1,'worker_chat','running','authorized','h','b','tok-2',NULL,'now',NULL);",
                )?;
                Ok(())
            })
            .unwrap();

        let running_details = store.run_report_details("r-run", 1).unwrap();
        assert_eq!(running_details.attempt_status, Some(AttemptStatus::Running));
        assert_eq!(running_details.end_reason, None);

        store
            .write(|db| {
                db.execute_batch(
                    "UPDATE turns SET status='cancelled', end_reason='cancel', ended_at='now' WHERE id=2;
                     UPDATE attempts SET status='cancelled', ended_at='now' WHERE id=1;",
                )?;
                Ok(())
            })
            .unwrap();
        let finished_details = store.run_report_details("r-run", 1).unwrap();
        assert_eq!(
            finished_details.attempt_status,
            Some(AttemptStatus::Cancelled)
        );
        assert_eq!(finished_details.end_reason, Some(EndReason::Cancel));
    }
}
