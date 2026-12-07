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

#[cfg(test)]
mod tests {
    use super::*;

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
