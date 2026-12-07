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

/// Parses a review verdict (`APPROVE`, `APPROVE WITH NITS`, or
/// `REQUEST CHANGES`) from the last line in the report starting with
/// `VERDICT:` (after trimming).
pub fn parse_review_report_verdict(report: &str) -> Option<&'static str> {
    report.lines().rev().find_map(parse_verdict_line).flatten()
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
            let end_reason: Option<EndReason> = match attempt_id {
                Some(aid) => db
                    .query_row(
                        "SELECT end_reason FROM turns
                         WHERE attempt_id=?1 AND mode!='consult' AND end_reason IS NOT NULL
                         ORDER BY id DESC LIMIT 1",
                        [aid],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                    .as_deref()
                    .map(decode_enum)
                    .transpose()?,
                None => None,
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
}
