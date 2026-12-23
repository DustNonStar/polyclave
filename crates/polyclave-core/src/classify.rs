use polyclave_proto::{RunStatus, WriterCheck};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BranchCheck {
    Absent,
    Present {
        tip: String,
        problem: Option<String>,
    },
    Unreadable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Verdict {
    pub status: RunStatus,
    pub observed_sha: Option<String>,
    pub result_sha: Option<String>,
    pub detail: Option<String>,
}

pub const RETRYABLE_DETAIL: &str = "retryable: no receipt and no mirror branch";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReviewReceipt<'a> {
    pub sha: Option<&'a str>,
    pub report: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReceiptKind<'a> {
    Commit(Option<&'a str>),
    ReviewOnly(Option<ReviewReceipt<'a>>),
}

pub fn classify_run(writer: WriterCheck, accepted: Option<&str>, branch: BranchCheck) -> Verdict {
    classify_run_with(writer, ReceiptKind::Commit(accepted), branch)
}

pub fn classify_review_run(
    writer: WriterCheck,
    receipt: Option<ReviewReceipt<'_>>,
    branch: BranchCheck,
) -> Verdict {
    classify_run_with(writer, ReceiptKind::ReviewOnly(receipt), branch)
}

/// Evaluates the Run verdict from writer isolation, the accepted receipt, and
/// the mirror branch state for both commit-producing and review-only Runs.
pub fn classify_run_with(
    writer: WriterCheck,
    receipt: ReceiptKind<'_>,
    branch: BranchCheck,
) -> Verdict {
    let mut v = Verdict {
        status: RunStatus::NeedsReview,
        observed_sha: None,
        result_sha: None,
        detail: None,
    };
    if branch == BranchCheck::Unreadable {
        v.status = RunStatus::Interrupted;
        v.detail = Some("mirror check failed".into());
        return v;
    }
    if let BranchCheck::Present { tip, .. } = &branch {
        v.observed_sha = Some(tip.clone());
    }
    if writer == WriterCheck::Possible {
        v.detail = Some("a writer may still have access to the old Attempt".into());
        return v;
    }
    let has_receipt = match receipt {
        ReceiptKind::Commit(sha) => sha.is_some(),
        ReceiptKind::ReviewOnly(r) => r.is_some(),
    };
    if !has_receipt && branch == BranchCheck::Absent {
        v.status = RunStatus::Interrupted;
        v.detail = Some(RETRYABLE_DETAIL.into());
        return v;
    }
    if let BranchCheck::Present {
        problem: Some(problem),
        ..
    } = branch
    {
        v.detail = Some(problem);
        return v;
    }
    match (receipt, branch) {
        (ReceiptKind::Commit(Some(sha)), BranchCheck::Present { tip, problem: None })
            if sha == tip =>
        {
            v.status = RunStatus::Done;
            v.result_sha = Some(tip);
        }
        (ReceiptKind::Commit(None), BranchCheck::Present { .. }) => {
            v.detail = Some("branch published without an accepted receipt".into());
        }
        (ReceiptKind::Commit(Some(_)), BranchCheck::Present { .. }) => {
            v.detail = Some("mirror tip differs from the receipt".into());
        }
        (ReceiptKind::Commit(Some(_)), BranchCheck::Absent) => {
            v.detail = Some("receipt exists but the mirror branch is missing".into());
        }
        (ReceiptKind::ReviewOnly(_), BranchCheck::Present { .. }) => {
            v.detail = Some("review-only run pushed unexpected branch commits".into());
        }
        (
            ReceiptKind::ReviewOnly(Some(ReviewReceipt {
                sha: None,
                report: Some(report),
            })),
            BranchCheck::Absent,
        ) if !report.trim().is_empty() => {
            v.status = RunStatus::Done;
        }
        (
            ReceiptKind::ReviewOnly(Some(ReviewReceipt { sha: Some(_), .. })),
            BranchCheck::Absent,
        ) => {
            v.detail = Some("review-only receipt unexpectedly included a commit SHA".into());
        }
        (ReceiptKind::ReviewOnly(Some(ReviewReceipt { sha: None, .. })), BranchCheck::Absent) => {
            v.detail = Some("review-only submission lacked a report".into());
        }
        (_, BranchCheck::Unreadable) => unreachable!("handled before evaluation"),
        (ReceiptKind::Commit(None), BranchCheck::Absent)
        | (ReceiptKind::ReviewOnly(None), BranchCheck::Absent) => {
            unreachable!("handled before evaluation")
        }
    }
    v
}

/// Causes that only the HTTP, TLS or socket layer reports.
const TRANSPORT_CAUSES: &[&str] = &[
    "error sending request",
    "error decoding response body",
    "transport error: ",
    "dns error",
    "tls handshake eof",
    "connection refused",
    "connection reset",
    "connection closed before message completed",
    "network is unreachable",
    "operation timed out",
    "request timed out",
    "idle timeout waiting for ",
    "stream closed before response.completed",
    "websocket closed by server before response.completed",
];

fn is_transport_cause(text: &str) -> bool {
    TRANSPORT_CAUSES.iter().any(|cause| {
        text.get(..cause.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(cause))
    })
}

/// Whether an error message from the Codex CLI itself names an infrastructure
/// failure. The message must start with a known diagnostic and name its cause:
/// a keyword such as "connection" somewhere in the text proves nothing. The
/// caller vouches that the text is not model output.
pub fn is_infrastructure_error(message: &str) -> bool {
    let mut message = message.trim();
    if let Some((_, cause)) = message
        .strip_prefix("Reconnecting... ")
        .and_then(|rest| rest.split_once('('))
    {
        message = cause;
    }
    if let Some(cause) = message.strip_prefix("failed to refresh available models: ") {
        if is_transport_cause(cause) {
            return true;
        }
        message = cause;
    }
    // A disconnected stream can also carry a model-side reason, such as an
    // output limit, so the prefix alone is not enough.
    for prefix in [
        "Connection failed: ",
        "stream disconnected before completion: ",
        "Error while reading the server response: ",
    ] {
        if let Some(cause) = message.strip_prefix(prefix) {
            return is_transport_cause(cause);
        }
    }
    ["unexpected status ", "exceeded retry limit, last status: "]
        .iter()
        .filter_map(|prefix| message.strip_prefix(prefix))
        .any(|status| {
            ["502 ", "503 ", "504 "]
                .iter()
                .any(|code| status.starts_with(code))
        })
}

/// The message of a `[timestamp] ERROR [spans:] codex_target: message` log line.
fn codex_error_log_message(line: &str) -> Option<&str> {
    let line = match line.split_once(' ') {
        Some((stamp, rest)) if stamp.starts_with(|c: char| c.is_ascii_digit()) => rest.trim_start(),
        _ => line,
    };
    let mut rest = line.strip_prefix("ERROR ")?;
    loop {
        let (head, tail) = rest.split_once(": ")?;
        if head.starts_with("codex")
            && head
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
        {
            return Some(tail);
        }
        if !(head.contains('{') && head.ends_with('}')) {
            return None;
        }
        rest = tail;
    }
}

/// The last infrastructure diagnostic in already redacted Codex stderr. A later
/// top-level `Error: ` line with another cause explains the exit instead.
pub fn codex_stderr_infrastructure_error(stderr: &str) -> Option<&str> {
    let mut found = None;
    for line in stderr.lines().map(str::trim) {
        let fatal = line
            .strip_prefix("Error: ")
            .or_else(|| line.strip_prefix("ERROR: "));
        let message = fatal
            .or_else(|| codex_error_log_message(line))
            .unwrap_or(line);
        if is_infrastructure_error(message) {
            found = Some(message);
        } else if fatal.is_some() {
            found = None;
        }
    }
    found
}

/// What the Codex stdout protocol says about how a turn ended. Only the CLI's
/// own `error` and `turn.failed` frames count; text inside items never does.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CodexTurnEvidence {
    model_reached: bool,
    /// The last failure not followed by further model work.
    failure: Option<String>,
}

impl CodexTurnEvidence {
    /// `reported` is the error message of this frame, already redacted.
    pub fn observe(&mut self, frame: &serde_json::Value, reported: Option<&str>) {
        match frame["type"].as_str() {
            Some("error" | "turn.failed") => {
                if let Some(message) = reported {
                    self.failure = Some(message.to_owned());
                }
            }
            // An item of type `error` is a warning of the CLI, not model work.
            Some("item.started" | "item.updated" | "item.completed")
                if frame["item"]["type"] == "error" => {}
            Some("item.started" | "item.updated" | "item.completed" | "turn.completed") => {
                self.model_reached = true;
                self.failure = None;
            }
            _ => {}
        }
    }

    /// The diagnostic that explains a non-zero exit as an infrastructure
    /// failure. A reported failure decides alone. Stderr has no order relative
    /// to stdout, so it counts only if the model never answered.
    pub fn infrastructure_error<'a>(&'a self, stderr: &'a str) -> Option<&'a str> {
        match &self.failure {
            Some(message) => is_infrastructure_error(message).then_some(message.as_str()),
            None if self.model_reached => None,
            None => codex_stderr_infrastructure_error(stderr),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_infrastructure_errors_by_explicit_diagnostic_only() {
        for message in [
            "failed to refresh available models: Connection failed: error sending request",
            "failed to refresh available models: error sending request for url (https://example.invalid/models)",
            "Connection failed: error sending request for url (https://example.invalid/responses)",
            "stream disconnected before completion: stream closed before response.completed",
            "stream disconnected before completion: Transport error: network error: error decoding response body",
            "Reconnecting... 2/5 (stream disconnected before completion: error sending request for url (https://example.invalid/))",
            "unexpected status 503 Service Unavailable: overloaded",
            "exceeded retry limit, last status: 502 Bad Gateway",
        ] {
            assert!(is_infrastructure_error(message), "{message}");
        }
        for message in [
            "",
            "connection",
            "warning: connection",
            "Connection failed",
            "Connection failed: ",
            "Connection failed: the test in my change",
            "Connection failed: é",
            "failed to refresh available models: unauthorized",
            "stream disconnected",
            "stream disconnected before completion: Incomplete response returned, reason: max_output_tokens",
            "I saw: Connection failed: error sending request",
            "unexpected status 400 Bad Request: error sending request",
            "exceeded retry limit, last status: 429 Too Many Requests",
            "usage limit reached",
        ] {
            assert!(!is_infrastructure_error(message), "{message}");
        }
    }

    #[test]
    fn classify_codex_stderr_by_line_and_origin() {
        let diagnostic =
            "failed to refresh available models: Connection failed: error sending request";
        for prefix in [
            "",
            "Error: ",
            "ERROR codex_core::models_manager: ",
            "2026-12-23T01:02:03.000Z ERROR codex_models_manager::manager: ",
            "2026-12-23T01:02:03.000Z ERROR session{id=a b}:turn{n=1}: codex_core: ",
        ] {
            let stderr = format!("starting\n{prefix}{diagnostic}\nshutting down\n");
            assert_eq!(
                codex_stderr_infrastructure_error(&stderr),
                Some(diagnostic),
                "{prefix}"
            );
        }
        for prefix in [
            "tool said ",
            "2026-12-23T01:02:03.000Z WARN codex_core: ",
            "2026-12-23T01:02:03.000Z ERROR rmcp::transport: ",
            "2026-12-23T01:02:03.000Z ERROR codex_core::exec: output: ",
        ] {
            let stderr = format!("{prefix}{diagnostic}\n");
            assert_eq!(codex_stderr_infrastructure_error(&stderr), None, "{prefix}");
        }
        let other_cause = format!("{diagnostic}\nError: invalid configuration\n");
        assert_eq!(codex_stderr_infrastructure_error(&other_cause), None);
    }

    #[test]
    fn classify_codex_turn_by_its_last_unrecovered_failure() {
        let infra = "Connection failed: error sending request";
        let item = serde_json::json!({"type":"item.completed","item":{"type":"agent_message","text":infra}});
        let warning =
            serde_json::json!({"type":"item.completed","item":{"type":"error","message":infra}});
        let failed = serde_json::json!({"type":"turn.failed"});

        let mut turn = CodexTurnEvidence::default();
        assert_eq!(turn.infrastructure_error(""), None);
        turn.observe(&warning, None);
        assert_eq!(turn.infrastructure_error(""), None);
        assert_eq!(turn.infrastructure_error(infra), Some(infra));
        turn.observe(&failed, Some(infra));
        assert_eq!(turn.infrastructure_error(""), Some(infra));
        // The CLI recovered: neither the old frame nor stderr explains the exit.
        turn.observe(&item, None);
        assert_eq!(turn.infrastructure_error(infra), None);
        turn.observe(&failed, Some(infra));
        assert_eq!(turn.infrastructure_error(""), Some(infra));
        turn.observe(&failed, Some("usage limit reached"));
        assert_eq!(turn.infrastructure_error(infra), None);
    }

    #[test]
    fn shared_edge_cases_match_across_commit_and_review_only_paths() {
        let valid_review = Some(ReviewReceipt {
            sha: None,
            report: Some("VERDICT: APPROVE"),
        });
        let present_clean = BranchCheck::Present {
            tip: "abc".into(),
            problem: None,
        };
        let present_problem = BranchCheck::Present {
            tip: "abc".into(),
            problem: Some("commit abc is missing its Run-Id trailer".into()),
        };

        // 1. Unreadable mirror branch always interrupts regardless of receipt or writer check.
        for writer in [WriterCheck::Excluded, WriterCheck::Possible] {
            let commit_v = classify_run(writer, Some("abc"), BranchCheck::Unreadable);
            let review_v = classify_review_run(writer, valid_review, BranchCheck::Unreadable);
            assert_eq!(commit_v.status, RunStatus::Interrupted);
            assert_eq!(commit_v, review_v);
        }

        // 2. Possible live writer never completes, even with a matching commit or valid report,
        //    and still records observed_sha when the mirror branch is present.
        for branch in [
            BranchCheck::Absent,
            present_clean.clone(),
            present_problem.clone(),
        ] {
            let commit_v = classify_run(WriterCheck::Possible, Some("abc"), branch.clone());
            let review_v = classify_review_run(WriterCheck::Possible, valid_review, branch);
            assert_eq!(commit_v.status, RunStatus::NeedsReview);
            assert_eq!(commit_v, review_v);
        }

        // 3. No receipt and absent mirror branch yields retryable Interrupted in both modes.
        let commit_retry = classify_run(WriterCheck::Excluded, None, BranchCheck::Absent);
        let review_retry = classify_review_run(WriterCheck::Excluded, None, BranchCheck::Absent);
        assert_eq!(commit_retry.status, RunStatus::Interrupted);
        assert_eq!(commit_retry.detail.as_deref(), Some(RETRYABLE_DETAIL));
        assert_eq!(commit_retry, review_retry);

        // 4. Mirror branch problem (e.g. missing Run-Id trailer) overrides receipt in both modes.
        let commit_prob = classify_run(WriterCheck::Excluded, Some("abc"), present_problem.clone());
        let review_prob = classify_review_run(WriterCheck::Excluded, valid_review, present_problem);
        assert_eq!(commit_prob.status, RunStatus::NeedsReview);
        assert_eq!(commit_prob, review_prob);

        // 5. Mode-specific verdicts when safety checks pass:
        let done_review =
            classify_review_run(WriterCheck::Excluded, valid_review, BranchCheck::Absent);
        assert_eq!(done_review.status, RunStatus::Done);
        assert_eq!(done_review.result_sha, None);

        let pushed_review = classify_review_run(WriterCheck::Excluded, valid_review, present_clean);
        assert_eq!(pushed_review.status, RunStatus::NeedsReview);
        assert_eq!(
            pushed_review.detail.as_deref(),
            Some("review-only run pushed unexpected branch commits")
        );

        let sha_in_review = classify_review_run(
            WriterCheck::Excluded,
            Some(ReviewReceipt {
                sha: Some("abc"),
                report: Some("VERDICT: APPROVE"),
            }),
            BranchCheck::Absent,
        );
        assert_eq!(sha_in_review.status, RunStatus::NeedsReview);
        assert_eq!(
            sha_in_review.detail.as_deref(),
            Some("review-only receipt unexpectedly included a commit SHA")
        );

        let blank_review = classify_review_run(
            WriterCheck::Excluded,
            Some(ReviewReceipt {
                sha: None,
                report: Some("   "),
            }),
            BranchCheck::Absent,
        );
        assert_eq!(blank_review.status, RunStatus::NeedsReview);
        assert_eq!(
            blank_review.detail.as_deref(),
            Some("review-only submission lacked a report")
        );
    }
}
