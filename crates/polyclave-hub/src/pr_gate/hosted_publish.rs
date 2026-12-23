//! The one path by which a reviewed candidate leaves this machine, shared by
//! per-Run and job-branch gates. Nothing here approves, arms or merges.
use super::*;
use polyclave_proto::PrReviewDto;

/// `Break` carries the gate as it was left when the step stopped it.
type Step<T> = Result<ControlFlow<PrGateDto, T>>;

fn stop<T>(gate: Result<PrGateDto>) -> Step<T> {
    gate.map(ControlFlow::Break)
}

/// Publish target: only the origin snapshotted at admission, and only when it
/// names exactly this GitHub repository.
pub(super) fn resolve_target(
    deps: &PrGateDeps,
    gate: &PrGateDto,
    req: &RunPrGateRequest,
) -> Step<PublishTarget> {
    let hub = req.hub_session_id.as_deref();
    if gate.base_branch.as_deref() != Some(req.base_branch.as_str()) {
        return stop(escalate(
            deps,
            &gate.id,
            hub,
            "target_changed",
            "the requested PR target does not match the Run; nothing was published",
        ));
    }
    let recorded_pr = gate.pr_number.map(u64::from);
    check_publication_source(&deps.store, &gate.id, req, &req.head_sha, recorded_pr)?;
    let snapshot = deps
        .store
        .run_origin_snapshot(&req.run_id)
        .map_err(map_store_err)?;
    match resolve_publish_target(snapshot.as_ref(), &req.repo_slug) {
        Ok(target) => Ok(ControlFlow::Continue(target)),
        Err(rejection) => stop(escalate(
            deps,
            &gate.id,
            hub,
            "publish_origin",
            &format!(
                "cannot publish to {}: {rejection}; nothing was pushed",
                req.repo_slug
            ),
        )),
    }
}

/// Everything that can refuse a publication before a reviewer or a check runs.
pub(super) async fn preflight(
    deps: &PrGateDeps,
    gate: &PrGateDto,
    req: &RunPrGateRequest,
    target: &PublishTarget,
) -> Step<()> {
    let hub = req.hub_session_id.as_deref();
    let checked = if req.scm_policy == ScmPolicy::DesignatedMerger {
        deps.scm
            .preflight_designated_merger(
                &req.repo_slug,
                &req.base_branch,
                designated_login(deps, req, gate)?,
            )
            .await
    } else {
        deps.scm
            .preflight_repo(&req.repo_slug, &req.base_branch, req.scm_policy)
            .await
    };
    let report = match checked {
        Ok(report) => report,
        Err(err) => {
            let err = map_scm_err(err);
            let _ = deps
                .store
                .set_pr_gate_failed(&gate.id, &sanitized_gate_failure(&err));
            return Err(err);
        }
    };
    if !report.passed {
        let summary = if report.issues.is_empty() {
            "PR preflight failed".to_owned()
        } else {
            format!("PR preflight failed: {}", report.issues.join("; "))
        };
        let _ = deps.store.fail_pr_gate_with_receipt(
            &gate.id,
            "PR preflight failed",
            &gate_receipt(&gate.id, FailureCategory::PolicyRefused, &summary),
        );
        enqueue_hub_notice(
            &deps.store,
            hub,
            &format!("pr_gate:{}:preflight_failed", gate.id),
            &summary,
        );
        return Err(Error::Http {
            status: 422,
            detail: summary,
        });
    }

    // GitHub computes the PR's diff from the remote base branch, so the branch
    // the PR merges into must still contain the reviewed baseline.
    if deps
        .pusher
        .confirm_review_base(target, &req.mirror_path, &req.base_branch, &req.base_sha)
        .await
        .is_err()
    {
        let outcome = match gate.pr_number {
            Some(number) => format!("PR #{number} was opened earlier and is left as it is"),
            None => "nothing was pushed and no PR was opened".into(),
        };
        let detail = format!(
                "the remote branch {} of {} no longer contains the reviewed base {}; the PR would show a range no reviewer read, so {outcome}",
                req.base_branch, req.repo_slug, req.base_sha
            );
        return stop(escalate_with_receipt(
            deps,
            &gate.id,
            hub,
            "review_base",
            &detail,
            &StructuredFailureReceipt {
                expected_sha: Some(req.base_sha.clone()),
                observed_sha: None,
                ..escalation_receipt(&gate.id, "review_base", &detail)
            },
        ));
    }
    // An already opened PR has its text; a resumed gate drafts nothing.
    if gate.pr_number.is_none()
        && publication::draft(&req.pr_title, &req.pr_body, &req.base_sha, &req.head_sha).is_none()
    {
        return stop(refuse_draft(deps, gate, req));
    }
    Ok(ControlFlow::Continue(()))
}

fn refuse_draft(deps: &PrGateDeps, gate: &PrGateDto, req: &RunPrGateRequest) -> Result<PrGateDto> {
    escalate(
        deps,
        &gate.id,
        req.hub_session_id.as_deref(),
        "publication_refused",
        "PR draft withheld: check source, length and private content; nothing was pushed",
    )
}

/// Pushes exactly the R1-verified `head`, opens or finds its PR, and publishes
/// `approvals`. A gate that already recorded its PR neither pushes nor opens
/// again, and a review with a GitHub ID is not submitted again.
///
/// A refusal means the destination is not this gate's to overwrite, so a
/// person decides; the branch is never forced.
pub(super) async fn publish(
    deps: &PrGateDeps,
    mut gate: PrGateDto,
    req: &RunPrGateRequest,
    head: &str,
    target: &PublishTarget,
    approvals: Vec<PrReviewDto>,
) -> Step<PrGateDto> {
    let hub = req.hub_session_id.as_deref();
    // Preflight can precede several independent review rounds.
    if req.review_mode != Some(ReviewMode::Off)
        && deps
            .pusher
            .confirm_review_base(target, &req.mirror_path, &req.base_branch, &req.base_sha)
            .await
            .is_err()
    {
        let detail = match gate.pr_number {
            Some(number) => format!(
                "The reviewed baseline changed; PR #{number} was opened earlier and is left as it is"
            ),
            None => {
                "The reviewed baseline changed before publication; nothing was pushed".to_owned()
            }
        };
        return stop(escalate_with_receipt(
            deps,
            &gate.id,
            hub,
            "review_base",
            &detail,
            &StructuredFailureReceipt {
                expected_sha: Some(req.base_sha.clone()),
                observed_sha: None,
                ..escalation_receipt(&gate.id, "review_base", &detail)
            },
        ));
    }
    if let Some(stopped) = candidate::publication_stopped(deps, &gate)? {
        return stop(Ok(stopped));
    }
    let recorded_pr = gate.pr_number.map(u64::from);
    check_publication_source(&deps.store, &gate.id, req, head, recorded_pr)?;

    let pr_number = if let Some(number) = recorded_pr {
        if is_combined_candidate(&deps.store, &gate)? {
            if let Some(stopped) = advance_pr(deps, &gate, req, head, target, number).await? {
                return stop(Ok(stopped));
            }
        }
        if let Some(stopped) = refuse_stale_pr(deps, &gate, req, head, number).await? {
            return stop(Ok(stopped));
        }
        number
    } else {
        let Some(body) = publication::draft(&req.pr_title, &req.pr_body, &req.base_sha, head)
        else {
            return stop(refuse_draft(deps, &gate, req));
        };
        match deps
            .pusher
            .push_verified_sha(target, &req.mirror_path, head, &req.branch, None)
            .await
        {
            Ok(()) => {}
            Err(Error::Publish) => {
                return stop(escalate(
                    deps,
                    &gate.id,
                    hub,
                    "push_refused",
                    &format!(
                        "refusing to publish {head} to {} on branch {}: the branch moved or already holds a different commit, so pushing would overwrite work this gate did not create; nothing was pushed and no PR was opened",
                        req.repo_slug, req.branch
                    ),
                ));
            }
            Err(Error::Policy) => {
                return stop(escalate(
                    deps,
                    &gate.id,
                    hub,
                    "push_unpublishable",
                    &format!(
                        "refusing to publish {head} to {} on branch {}: the SHA is not a commit of the host mirror, or the branch name is not a valid ref; nothing was pushed",
                        req.repo_slug, req.branch
                    ),
                ));
            }
            Err(err) => return Err(err),
        }
        if let Some(stopped) = candidate::publication_stopped(deps, &gate)? {
            return stop(Ok(stopped));
        }
        let pr = deps
            .scm
            .open_or_find_pr(OpenPrRequest {
                repo_slug: req.repo_slug.clone(),
                head_branch: req.branch.clone(),
                base_branch: req.base_branch.clone(),
                title: req.pr_title.clone(),
                body,
            })
            .await
            .map_err(map_scm_err)?;
        gate = deps
            .store
            .record_pr_opened(&gate.id, pr.number as u32, &pr.html_url)
            .map_err(map_store_err)?;
        pr.number
    };

    for review in approvals {
        if review.github_review_id.is_some() {
            continue;
        }
        if let Some(stopped) = candidate::publication_stopped(deps, &gate)? {
            return stop(Ok(stopped));
        }
        check_publication_source(&deps.store, &gate.id, req, head, Some(pr_number))?;
        if let Some(stopped) = refuse_stale_pr(deps, &gate, req, head, pr_number).await? {
            return stop(Ok(stopped));
        }
        let review_id = review.id.clone();
        let Some(submission) = review_submission(req, head, pr_number, review) else {
            return stop(escalate(
                deps,
                &gate.id,
                hub,
                "publication_refused",
                "review withheld: check source, length and private content",
            ));
        };
        let submitted = deps
            .scm
            .submit_review(submission)
            .await
            .map_err(map_scm_err)?;
        gate = deps
            .store
            .link_published_review(&gate.id, &review_id, head, submitted.id as i64)
            .map_err(map_store_err)?;
    }

    request_designated_review(deps, req, &gate, pr_number).await?;
    Ok(ControlFlow::Continue(gate))
}

/// How often the PR is read again until GitHub shows the pushed head.
const PR_HEAD_READS: usize = 5;

/// Moves an open PR of this gate forward to its reviewed combined commit. Only a
/// fast-forward from the head that the PR has now is pushed; everything else is
/// left to [`refuse_stale_pr`], which runs next.
async fn advance_pr(
    deps: &PrGateDeps,
    gate: &PrGateDto,
    req: &RunPrGateRequest,
    head: &str,
    target: &PublishTarget,
    pr_number: u64,
) -> Result<Option<PrGateDto>> {
    let read = || async {
        deps.scm
            .get_pr_state(&req.repo_slug, pr_number)
            .await
            .map_err(map_scm_err)
    };
    let remote = read().await?;
    if remote.merged
        || !remote.state.eq_ignore_ascii_case("open")
        || remote.head_sha == head
        || verify_strict_fast_forward(&req.mirror_path, &remote.head_sha, head).is_err()
    {
        return Ok(None);
    }
    match deps
        .pusher
        .push_verified_sha(
            target,
            &req.mirror_path,
            head,
            &req.branch,
            Some(&remote.head_sha),
        )
        .await
    {
        Ok(()) => {}
        Err(Error::Publish) => {
            return escalate(
                deps,
                &gate.id,
                req.hub_session_id.as_deref(),
                "push_refused",
                &format!(
                    "refusing to publish {head} to {} on branch {}: the branch moved; nothing was pushed",
                    req.repo_slug, req.branch
                ),
            )
            .map(Some);
        }
        Err(err) => return Err(err),
    }
    for _ in 0..PR_HEAD_READS {
        if read().await?.head_sha != remote.head_sha {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    Ok(None)
}

/// Escalates unless the remote PR is open at exactly the reviewed head.
async fn refuse_stale_pr(
    deps: &PrGateDeps,
    gate: &PrGateDto,
    req: &RunPrGateRequest,
    head: &str,
    pr_number: u64,
) -> Result<Option<PrGateDto>> {
    let remote = deps
        .scm
        .get_pr_state(&req.repo_slug, pr_number)
        .await
        .map_err(map_scm_err)?;
    if !remote.merged && remote.state.eq_ignore_ascii_case("open") && remote.head_sha == head {
        return Ok(None);
    }
    let detail = format!(
            "refusing stale review on PR #{pr_number}: remote PR state is {} (merged={}) at {}, expected open at {head}",
            remote.state, remote.merged, remote.head_sha
        );
    escalate_with_receipt(
        deps,
        &gate.id,
        req.hub_session_id.as_deref(),
        "stale_review_refused",
        &detail,
        &StructuredFailureReceipt {
            expected_sha: Some(head.to_owned()),
            observed_sha: Some(remote.head_sha.clone()),
            ..escalation_receipt(&gate.id, "stale_review_refused", &detail)
        },
    )
    .map(Some)
}

fn review_submission(
    req: &RunPrGateRequest,
    head: &str,
    pr_number: u64,
    review: PrReviewDto,
) -> Option<SubmitReviewRequest> {
    let comment = matches!(
        req.scm_policy,
        ScmPolicy::SingleAccount | ScmPolicy::DesignatedMerger
    );
    let vendor = vendor_slug(review.reviewer_vendor);
    let body = if comment {
        format!(
            "Polyclave review verdict: approve\n{}\n\n{}",
            crate::scm::format_agent_reviewer_marker(vendor, &review.reviewer_model, head),
            review.comments
        )
    } else {
        review.comments
    };
    let mut submission = SubmitReviewRequest {
        scm_policy: req.scm_policy,
        repo_slug: req.repo_slug.clone(),
        pr_number,
        reviewed_sha: head.to_owned(),
        vendor: vendor.to_owned(),
        model: review.reviewer_model,
        event: if comment {
            ReviewEvent::Comment
        } else {
            ReviewEvent::Approve
        },
        body,
    };
    submission.body = publication::review_body(&submission)?;
    Some(submission)
}

/// Publishes a reviewed job branch just before it is handed to a person. A
/// local gate has no `target` and passes through untouched.
///
/// The gate waits in `awaiting_checks` meanwhile: a restart then resumes from
/// the recorded receipts, without asking a reviewer again.
pub(super) async fn publish_job_branch(
    deps: &PrGateDeps,
    gate: PrGateDto,
    req: &RunPrGateRequest,
    head: &str,
    target: Option<&PublishTarget>,
) -> Step<PrGateDto> {
    let Some(target) = target else {
        return Ok(ControlFlow::Continue(gate));
    };
    let gate = deps
        .store
        .set_pr_gate_status_unless_terminal(&gate.id, PrGateStatus::AwaitingChecks)
        .map_err(map_store_err)?;
    if gate.status != PrGateStatus::AwaitingChecks {
        return stop(Ok(gate));
    }
    // The final round only: earlier verdicts on this head do not count.
    let mut approvals: Vec<_> = gate
        .reviews
        .iter()
        .rev()
        .take_while(|r| r.reviewed_sha == head && r.verdict == ReviewVerdict::Approve)
        .cloned()
        .collect();
    approvals.reverse();
    if approvals.is_empty() {
        return Err(Error::Policy);
    }
    let gate = match publish(deps, gate, req, head, target, approvals).await? {
        ControlFlow::Continue(gate) => gate,
        stopped => return Ok(stopped),
    };
    Ok(match candidate::publication_stopped(deps, &gate)? {
        Some(stopped) => ControlFlow::Break(stopped),
        None => ControlFlow::Continue(gate),
    })
}
