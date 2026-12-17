//! Selection and coverage are properties of one candidate, not of a gate ID.
use super::*;

pub(super) struct CandidateReview {
    pub(super) seats: Vec<ReviewerSpec>,
    pub(super) plan: ReviewPlan,
    pub(super) receipt: ReviewCoverageDto,
    pub(super) anchor: Option<ReviewAnchor>,
    full_paths: Vec<String>,
    high_risk: bool,
}

fn risk(store: &Store, req: &RunPrGateRequest, paths: &[String]) -> Result<bool> {
    let repo = store
        .get_repo_scm_setting(&req.repo_slug)
        .map_err(map_store_err)?;
    let sensitive = repo
        .as_ref()
        .map_or(&[][..], |s| s.extra_sensitive_paths.as_slice());
    Ok(req.is_high_risk
        || repository_high_risk_reason(
            &req.mirror_path,
            &req.base_sha,
            paths,
            &req.touched_paths,
            sensitive,
        )?
        .is_some())
}

impl CandidateReview {
    pub(super) fn prepare(
        deps: &PrGateDeps,
        req: &RunPrGateRequest,
        gate: &PrGateDto,
        admitted: &[ReviewerSpec],
        previous: Option<&ReviewAnchor>,
    ) -> Result<Self> {
        let mut plan = review_plan(&req.mirror_path, &req.base_sha, &gate.head_sha)?;
        let mut receipt = coverage(&plan, &req.base_sha, &gate.head_sha)?;
        if plan.too_large || plan.chunks.is_empty() {
            return Err(Error::ReviewCoverage);
        }
        let full_paths: Vec<_> = plan.files.iter().map(|f| f.path.clone()).collect();
        let high_risk = risk(&deps.store, req, &full_paths)?;
        let seats = select_for_risk(&deps.store, req, high_risk)?;
        if seats.is_empty() {
            return Err(Error::Policy);
        }
        for seat in seats.iter().filter(|seat| !admitted.contains(seat)) {
            deps.reviewer.check_available(seat)?;
        }
        let anchor = if !high_risk && seats.len() == 1 && receipt.excluded.is_empty() {
            ReviewAnchor::capture(&deps.store, req, gate, &receipt, &seats[0])
        } else {
            None
        };
        if let Some((delta, proof)) = previous
            .zip(anchor.as_ref())
            .and_then(|(old, now)| old.increment(req, gate, now))
        {
            plan = delta;
            receipt = proof;
        }
        Ok(Self {
            seats,
            plan,
            receipt,
            anchor,
            full_paths,
            high_risk,
        })
    }

    pub(super) fn still_current(
        &self,
        deps: &PrGateDeps,
        req: &RunPrGateRequest,
        gate: &PrGateDto,
        head: &str,
    ) -> Result<bool> {
        if gate.head_sha != head
            || gate.base_sha != req.base_sha
            || self.receipt.head_sha != head
            || risk(&deps.store, req, &self.full_paths)? != self.high_risk
        {
            return Ok(false);
        }
        if self.receipt.base_sha != req.base_sha {
            let Some(anchor) = &self.anchor else {
                return Ok(false);
            };
            if ReviewAnchor::capture(&deps.store, req, gate, &anchor.full, &self.seats[0])
                != self.anchor
            {
                return Ok(false);
            }
        }
        let mut approvals: Vec<_> = gate
            .reviews
            .iter()
            .rev()
            .take_while(|r| {
                r.reviewed_sha == head
                    && r.verdict == ReviewVerdict::Approve
                    && r.coverage.as_ref() == Some(&self.receipt)
            })
            .collect();
        Ok(self.seats.iter().all(|seat| {
            if let Some(i) = approvals.iter().position(|r| {
                r.reviewer_vendor == seat.vendor
                    && normalize_reviewer_model(&r.reviewer_model) == seat.model
            }) {
                approvals.swap_remove(i);
                true
            } else {
                false
            }
        }))
    }

    pub(super) fn overview(&self) -> String {
        let mut overview = format!(
            "Commits:\n{}\nStat:\n{}\nExcluded files:\n{}",
            self.plan.commits,
            self.plan.stat,
            self.plan
                .files
                .iter()
                .filter_map(|f| f.excluded.map(|r| format!("{}: {r}", f.path)))
                .collect::<Vec<_>>()
                .join("\n")
        );
        if self
            .anchor
            .as_ref()
            .is_some_and(|anchor| anchor.full.base_sha != self.receipt.base_sha)
        {
            overview.push_str(&format!("\nIndependent incremental review from {}. Check the spelling correction and any affected unchanged text. If uncertain, request full review; do not assume prior approval.", self.receipt.base_sha));
        } else if self.anchor.is_some() {
            overview.push_str("\nIf the only required change is a plain-text spelling correction, include a separate line: Only typo: docs/file.txt:LINE (one-based).");
        }
        overview
    }
}

/// Never use an old admission panel or status alone as evidence after restart.
/// Check actual recorded seats without resolving or calling a model again.
pub(super) fn can_resume_checks(
    store: &Store,
    req: &RunPrGateRequest,
    gate: &PrGateDto,
) -> std::result::Result<(), &'static str> {
    const COVERAGE_ERR: &str =
        "Cannot verify independent review coverage for this head; check the candidate before resuming";
    const MISSING_SEAT_ERR: &str =
        "Cannot verify independent review coverage for this head: a required reviewer seat is missing from the recorded receipts; check the candidate before resuming";

    let Ok(plan) = review_plan(&req.mirror_path, &gate.base_sha, &gate.head_sha) else {
        return Err(COVERAGE_ERR);
    };
    let Ok(receipt) = coverage(&plan, &gate.base_sha, &gate.head_sha) else {
        return Err(COVERAGE_ERR);
    };
    if gate.head_sha != req.head_sha
        || gate.base_sha != req.base_sha
        || plan.too_large
        || plan.chunks.is_empty()
    {
        return Err(COVERAGE_ERR);
    }
    let paths: Vec<_> = plan.files.into_iter().map(|file| file.path).collect();
    let Ok(high_risk) = risk(store, req, &paths) else {
        return Err(COVERAGE_ERR);
    };
    let mut recorded = req.clone();
    recorded.reviewers.clear();
    for r in gate
        .reviews
        .iter()
        .filter(|r| r.reviewed_sha == gate.head_sha)
    {
        if r.verdict != ReviewVerdict::Approve || r.coverage.as_ref() != Some(&receipt) {
            return Err(COVERAGE_ERR);
        }
        recorded.reviewers.push(ReviewerSpec {
            vendor: r.reviewer_vendor,
            model: r.reviewer_model.clone(),
            reasoning_effort: None,
        });
    }
    if recorded.reviewers.is_empty()
        || !select_for_risk(store, &recorded, high_risk).is_ok_and(|seats| !seats.is_empty())
    {
        return Err(COVERAGE_ERR);
    }

    let Ok(policy) = store.get_review_policy() else {
        return Err(COVERAGE_ERR);
    };
    let mode = req.review_mode.or(gate.review_mode).unwrap_or(policy.mode);
    if matches!(
        mode,
        ReviewMode::TokenSaverBlind | ReviewMode::MilestoneCrossReview
    ) {
        let mut required: Vec<(Vendor, String)> = policy
            .blind_seats
            .iter()
            .map(|seat| {
                (
                    seat.vendor,
                    normalize_reviewer_model(seat.model.as_deref().unwrap_or_default()),
                )
            })
            .collect();
        if required.is_empty() {
            required = req
                .reviewers
                .iter()
                .map(|r| (r.vendor, normalize_reviewer_model(&r.model)))
                .collect();
        }
        let mut remaining = recorded.reviewers.clone();
        for (vendor, model) in required {
            let Some(index) = remaining
                .iter()
                .position(|r| r.vendor == vendor && normalize_reviewer_model(&r.model) == model)
            else {
                return Err(MISSING_SEAT_ERR);
            };
            remaining.swap_remove(index);
        }
        let mut remaining_req = recorded.reviewers.clone();
        for r in &req.reviewers {
            let model = normalize_reviewer_model(&r.model);
            let Some(index) = remaining_req.iter().position(|rec| {
                rec.vendor == r.vendor && normalize_reviewer_model(&rec.model) == model
            }) else {
                return Err(MISSING_SEAT_ERR);
            };
            remaining_req.swap_remove(index);
        }
    }
    Ok(())
}

pub(super) fn publication_stopped(
    deps: &PrGateDeps,
    gate: &PrGateDto,
) -> Result<Option<PrGateDto>> {
    let live = deps.store.pr_gate(&gate.id).map_err(map_store_err)?;
    if live.status != gate.status {
        return Ok(Some(live));
    }
    if live.head_sha != gate.head_sha || live.reviews != gate.reviews {
        return Err(Error::Policy);
    }
    if deps.store.pause_state().map_err(map_store_err)?.paused {
        return deps
            .store
            .set_pr_gate_status_unless_terminal(&gate.id, PrGateStatus::Paused)
            .map(Some)
            .map_err(map_store_err);
    }
    Ok(None)
}

#[derive(PartialEq)]
pub(super) struct ReviewAnchor {
    full: ReviewCoverageDto,
    repo: String,
    policy: polyclave_proto::ReviewPolicyDto,
    setting: Option<polyclave_proto::RepoScmSettingDto>,
    mandate: serde_json::Value,
    seat: ReviewerSpec,
}

impl ReviewAnchor {
    fn capture(
        store: &Store,
        req: &RunPrGateRequest,
        gate: &PrGateDto,
        receipt: &ReviewCoverageDto,
        seat: &ReviewerSpec,
    ) -> Option<Self> {
        // Remote ancestry alone cannot prove an unchanged target tip. No
        // incremental review after restart or with a cross-review panel.
        if req.scm_policy != ScmPolicy::LocalOnly
            || gate.review_mode != Some(ReviewMode::DailyHeterogeneous)
            || !receipt
                .chunks
                .iter()
                .flat_map(|c| &c.files)
                .any(|p| p.starts_with("docs/") && p.ends_with(".txt"))
        {
            return None;
        }
        let (ticket, mandate) = store.hub_ticket_mandate(&gate.ticket_id).ok()?;
        let git = resolve_cli_binary(Path::new("git")).ok()?;
        let target = clean_git(&git, Path::new(&ticket.repo))
            .args([
                "rev-parse",
                "--verify",
                &format!("refs/heads/{}", req.base_branch),
            ])
            .output()
            .ok()?;
        if !target.status.success()
            || std::str::from_utf8(&target.stdout).ok()?.trim() != req.base_sha
            || mandate.get("allowed_paths")? != &serde_json::json!(req.touched_paths)
            || mandate.get("goal")?.as_str()?.trim().is_empty()
        {
            return None;
        }
        Some(Self {
            full: receipt.clone(),
            repo: ticket.repo,
            mandate,
            seat: seat.clone(),
            policy: store.get_review_policy().ok()?,
            setting: store.get_repo_scm_setting(&req.repo_slug).ok()?,
        })
    }

    fn increment(
        &self,
        req: &RunPrGateRequest,
        gate: &PrGateDto,
        now: &Self,
    ) -> Option<(ReviewPlan, ReviewCoverageDto)> {
        // Deliberately narrow: one correction after one complete first pass.
        // Any further change, drift or ambiguity gets the full cumulative range.
        if gate.revise_rounds != 1
            || self.full.head_sha != req.head_sha
            || self.repo != now.repo
            || self.policy != now.policy
            || self.setting != now.setting
            || self.mandate != now.mandate
            || self.seat != now.seat
        {
            return None;
        }
        let [prior] = gate.reviews.as_slice() else {
            return None;
        };
        if prior.verdict != ReviewVerdict::Revise
            || prior.reviewer_vendor != self.seat.vendor
            || normalize_reviewer_model(&prior.reviewer_model) != self.seat.model
            || prior.reviewed_sha != self.full.head_sha
            || prior.coverage.as_ref() != Some(&self.full)
            || !missing_review_sections(&prior.comments).is_empty()
            || !prior
                .comments
                .trim_end()
                .ends_with("VERDICT: REQUEST CHANGES")
        {
            return None;
        }
        let mut issues = prior
            .comments
            .lines()
            .filter_map(|l| l.strip_prefix("Only typo: "));
        let (path, line) = issues.next()?.rsplit_once(':')?;
        if issues.next().is_some()
            || !path.starts_with("docs/")
            || !path.ends_with(".txt")
            || !self
                .full
                .chunks
                .iter()
                .any(|chunk| chunk.files.iter().any(|file| file == path))
        {
            return None;
        }
        let old = &self.full.head_sha;
        verify_strict_fast_forward(&req.mirror_path, old, &gate.head_sha).ok()?;
        let plan = review_plan(&req.mirror_path, old, &gate.head_sha).ok()?;
        let [file] = plan.files.as_slice() else {
            return None;
        };
        let [part] = plan.chunks.as_slice() else {
            return None;
        };
        if file.path != path
            || file.excluded.is_some()
            || !prose_only(&part.text, line.parse().ok()?)
        {
            return None;
        }
        let proof = coverage(&plan, old, &gate.head_sha).ok()?;
        Some((plan, proof))
    }
}

// Git's ordinary one-hunk text patch only; no mode, link or metadata changes.
fn prose_only(patch: &str, line: usize) -> bool {
    let mut lines = patch.lines();
    if !lines.next().is_some_and(|l| l.starts_with("diff --git "))
        || !lines
            .next()
            .is_some_and(|l| l.starts_with("index ") && l.ends_with(" 100644"))
        || !lines.next().is_some_and(|l| l.starts_with("--- a/"))
        || !lines.next().is_some_and(|l| l.starts_with("+++ b/"))
    {
        return false;
    }
    let Some(mut pos) = lines
        .next()
        .and_then(|l| l.strip_prefix("@@ -"))
        .and_then(|s| s.split([',', ' ']).next())
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return false;
    };
    let mut changed = Vec::new();
    for text in lines {
        if text.starts_with(' ') {
            pos += 1;
        } else if pos == line
            && text.starts_with(['-', '+'])
            && text[1..].chars().all(|c| c.is_alphabetic() || c == ' ')
        {
            changed.push(text);
        } else {
            return false;
        }
    }
    let [before, after] = changed.as_slice() else {
        return false;
    };
    let (Some(a), Some(b)) = (before.strip_prefix('-'), after.strip_prefix('+')) else {
        return false;
    };
    // Drop the shared prefix, then require at most one changed letter.
    if a.trim().is_empty() || b.trim().is_empty() {
        return false;
    }
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let a = a.chars().skip(common);
    let b = b.chars().skip(common);
    a.clone().skip(1).eq(b.clone()) || b.clone().skip(1).eq(a.clone()) || a.skip(1).eq(b.skip(1))
}
