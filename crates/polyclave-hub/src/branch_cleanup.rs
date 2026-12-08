//! Host branch and mirror-ref cleanup after confirmed merges and one-time
//! project startup maintenance.
//!
//! Safety invariants enforced on every path:
//! - Never touch remotes.
//! - Never delete any branch checked out in any worktree (`git worktree list --porcelain`
//!   plus `HEAD`).
//! - Never delete any ref not matching `refs/heads/polyclave/<runId>` (project) or
//!   `refs/heads/agent/<runId>/a<n>` (mirror) for a Run ID known in the store.
//! - Delete atomically via `git update-ref --no-deref -d <ref> <oldsha>` so a
//!   concurrently moved ref is never deleted.
//! - Failures are logged and recorded in the report and never fail a merge.

use crate::pr_gate::clean_git;
use polyclave_os::{canonical_real_path, resolve_cli_binary};
use polyclave_proto::{PrGateDto, PrGateKind, PrGateStatus, RunStatus};
use polyclave_store::{RunCleanupInfo, Store};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    process::Output,
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeletedRefEntry {
    pub repo_kind: String,
    pub run_id: Option<String>,
    pub ref_name: String,
    pub old_sha: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeptRefEntry {
    pub repo_kind: String,
    pub run_id: Option<String>,
    pub ref_name: String,
    pub tip_sha: Option<String>,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CleanupErrorEntry {
    pub repo_kind: String,
    pub run_id: Option<String>,
    pub ref_name: Option<String>,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BranchCleanupReport {
    pub deleted: Vec<DeletedRefEntry>,
    pub kept: Vec<KeptRefEntry>,
    pub errors: Vec<CleanupErrorEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CherryStatus {
    Empty,
    AllMinus,
    HasPlus,
}

fn is_valid_oid(oid: &str) -> bool {
    oid.len() == 40
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_valid_run_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn exact_polyclave_run_id(ref_name: &str) -> Option<&str> {
    let rest = ref_name.strip_prefix("refs/heads/polyclave/")?;
    is_valid_run_id(rest).then_some(rest)
}

fn exact_mirror_attempt_ref(ref_name: &str, run_id: &str) -> bool {
    if !is_valid_run_id(run_id) {
        return false;
    }
    let prefix = format!("refs/heads/agent/{run_id}/");
    let Some(suffix) = ref_name.strip_prefix(&prefix) else {
        return false;
    };
    let Some(digits) = suffix.strip_prefix('a') else {
        return false;
    };
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && digits
            .parse::<u32>()
            .is_ok_and(|n| n >= 1 && format!("a{n}") == suffix)
}

fn status_slug(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Pending => "pending",
        RunStatus::Running => "running",
        RunStatus::Done => "done",
        RunStatus::Interrupted => "interrupted",
        RunStatus::Failed => "failed",
        RunStatus::NeedsReview => "needs_review",
    }
}

fn run_git(git: &Path, dir: &Path, args: &[&str]) -> std::result::Result<Output, String> {
    let mut cmd = clean_git(git, dir);
    cmd.env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args(args);
    cmd.output()
        .map_err(|err| format!("git {} failed to execute: {err}", args.join(" ")))
}

fn checked_out_branches(git: &Path, repo: &Path) -> std::result::Result<HashSet<String>, String> {
    let out = run_git(git, repo, &["worktree", "list", "--porcelain"])?;
    if !out.status.success() {
        return Err(format!(
            "git worktree list --porcelain failed (exit {:?})",
            out.status.code()
        ));
    }
    let mut checked_out = HashSet::new();
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some(branch) = line.strip_prefix("branch ") {
            let trimmed = branch.trim();
            if !trimmed.is_empty() {
                checked_out.insert(trimmed.to_owned());
            }
        }
    }
    let head = run_git(git, repo, &["symbolic-ref", "--quiet", "HEAD"])?;
    if head.status.success() {
        let sym = String::from_utf8_lossy(&head.stdout).trim().to_owned();
        if sym.starts_with("refs/heads/") {
            checked_out.insert(sym);
        }
    }
    Ok(checked_out)
}

fn list_refs_with_tips(
    git: &Path,
    dir: &Path,
    prefix: &str,
) -> std::result::Result<BTreeMap<String, String>, String> {
    let out = run_git(
        git,
        dir,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(objectname)",
            prefix,
        ],
    )?;
    if !out.status.success() {
        return Err(format!(
            "git for-each-ref {prefix} failed (exit {:?})",
            out.status.code()
        ));
    }
    let mut refs = BTreeMap::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        let Some((name, oid)) = trimmed.split_once('\t') else {
            return Err(format!("unexpected for-each-ref output: {trimmed}"));
        };
        if !is_valid_oid(oid) {
            return Err(format!("invalid object id for ref {name}: {oid}"));
        }
        refs.insert(name.to_owned(), oid.to_owned());
    }
    Ok(refs)
}

fn safe_delete_ref(
    git: &Path,
    dir: &Path,
    ref_name: &str,
    old_sha: &str,
    checked_out: &HashSet<String>,
) -> std::result::Result<(), String> {
    if checked_out.contains(ref_name) {
        return Err(format!("ref {ref_name} is checked out in a worktree"));
    }
    if !is_valid_oid(old_sha) {
        return Err(format!("invalid expected sha for {ref_name}: {old_sha}"));
    }
    let fmt = run_git(git, dir, &["check-ref-format", ref_name])?;
    if !fmt.status.success() {
        return Err(format!("invalid ref format: {ref_name}"));
    }
    let del = run_git(
        git,
        dir,
        &["update-ref", "--no-deref", "-d", ref_name, old_sha],
    )?;
    if !del.status.success() {
        let stderr = String::from_utf8_lossy(&del.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("git update-ref -d {ref_name} {old_sha} failed")
        } else {
            format!("git update-ref -d {ref_name} {old_sha} failed: {stderr}")
        });
    }
    Ok(())
}

fn cherry_status(
    git: &Path,
    repo: &Path,
    upstream: &str,
    head: &str,
) -> std::result::Result<CherryStatus, String> {
    let out = run_git(git, repo, &["cherry", upstream, head])?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("git cherry {upstream} {head} failed")
        } else {
            format!("git cherry {upstream} {head} failed: {stderr}")
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut saw_minus = false;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("- ") {
            saw_minus = true;
        } else {
            return Ok(CherryStatus::HasPlus);
        }
    }
    if saw_minus {
        Ok(CherryStatus::AllMinus)
    } else {
        Ok(CherryStatus::Empty)
    }
}

fn is_ancestor(git: &Path, dir: &Path, ancestor: &str, descendant: &str) -> bool {
    if !is_valid_oid(ancestor) || !is_valid_oid(descendant) {
        return false;
    }
    run_git(
        dir_or_git(git),
        dir,
        &["merge-base", "--is-ancestor", ancestor, descendant],
    )
    .is_ok_and(|out| out.status.code() == Some(0))
}

fn dir_or_git(git: &Path) -> &Path {
    git
}

fn rev_list_range(
    git: &Path,
    dir: &Path,
    base_sha: &str,
    head_sha: &str,
) -> std::result::Result<HashSet<String>, String> {
    if !is_valid_oid(base_sha) || !is_valid_oid(head_sha) {
        return Err("invalid base or head sha for rev-list".to_owned());
    }
    let range = format!("{base_sha}..{head_sha}");
    let out = run_git(git, dir, &["rev-list", &range])?;
    if !out.status.success() {
        return Err(format!("git rev-list {range} failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

fn resolve_main_ref(git: &Path, repo: &Path) -> Option<String> {
    for candidate in ["refs/heads/main", "refs/heads/master"] {
        if run_git(git, repo, &["show-ref", "--verify", "--quiet", candidate])
            .is_ok_and(|out| out.status.success())
        {
            return Some(candidate.to_owned());
        }
    }
    let origin_head = run_git(
        git,
        repo,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    )
    .ok()?;
    if !origin_head.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&origin_head.stdout)
        .trim()
        .strip_prefix("refs/remotes/origin/")?
        .to_owned();
    if name.is_empty() || name.starts_with("lead/") {
        return None;
    }
    let full = format!("refs/heads/{name}");
    run_git(git, repo, &["show-ref", "--verify", "--quiet", &full])
        .is_ok_and(|out| out.status.success())
        .then_some(full)
}

fn delete_mirror_attempt_refs(
    git: &Path,
    mirror: &Path,
    run_id: &str,
    reason: &str,
    report: &mut BranchCleanupReport,
) {
    if !is_valid_run_id(run_id) || mirror.as_os_str().is_empty() || !mirror.is_dir() {
        return;
    }
    let mirror = canonical_real_path(mirror).unwrap_or_else(|_| mirror.to_path_buf());
    let mirror_checked_out = match checked_out_branches(git, &mirror) {
        Ok(set) => set,
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "mirror".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: None,
                detail,
            });
            return;
        }
    };
    let prefix = format!("refs/heads/agent/{run_id}/");
    let refs = match list_refs_with_tips(git, &mirror, &prefix) {
        Ok(refs) => refs,
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "mirror".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: None,
                detail,
            });
            return;
        }
    };
    for (ref_name, tip_sha) in refs {
        if !exact_mirror_attempt_ref(&ref_name, run_id) {
            report.kept.push(KeptRefEntry {
                repo_kind: "mirror".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name,
                tip_sha: Some(tip_sha),
                reason: "does not match refs/heads/agent/<runId>/a<n>".to_owned(),
            });
            continue;
        }
        if mirror_checked_out.contains(&ref_name) {
            report.kept.push(KeptRefEntry {
                repo_kind: "mirror".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name,
                tip_sha: Some(tip_sha),
                reason: "checked out in a worktree".to_owned(),
            });
            continue;
        }
        match safe_delete_ref(git, &mirror, &ref_name, &tip_sha, &mirror_checked_out) {
            Ok(()) => report.deleted.push(DeletedRefEntry {
                repo_kind: "mirror".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name,
                old_sha: tip_sha,
                reason: reason.to_owned(),
            }),
            Err(detail) => {
                report.errors.push(CleanupErrorEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: Some(ref_name.clone()),
                    detail,
                });
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name,
                    tip_sha: Some(tip_sha),
                    reason: "delete failed".to_owned(),
                });
            }
        }
    }
}

fn keep_mirror_attempt_refs(
    git: &Path,
    mirror: &Path,
    run_id: &str,
    reason: &str,
    report: &mut BranchCleanupReport,
) {
    if !is_valid_run_id(run_id) || mirror.as_os_str().is_empty() || !mirror.is_dir() {
        return;
    }
    let mirror = canonical_real_path(mirror).unwrap_or_else(|_| mirror.to_path_buf());
    let prefix = format!("refs/heads/agent/{run_id}/");
    if let Ok(refs) = list_refs_with_tips(git, &mirror, &prefix) {
        for (ref_name, tip_sha) in refs {
            if exact_mirror_attempt_ref(&ref_name, run_id) {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name,
                    tip_sha: Some(tip_sha),
                    reason: reason.to_owned(),
                });
            }
        }
    }
}

fn log_report(context: &str, report: &BranchCleanupReport) {
    if !report.deleted.is_empty() || !report.kept.is_empty() || !report.errors.is_empty() {
        eprintln!(
            "branch cleanup ({context}): {} deleted, {} kept, {} errors",
            report.deleted.len(),
            report.kept.len(),
            report.errors.len()
        );
    }
    for err in &report.errors {
        eprintln!(
            "branch cleanup error ({context}) [{} {} {:?}]: {}",
            err.repo_kind,
            err.run_id.as_deref().unwrap_or("-"),
            err.ref_name,
            err.detail
        );
    }
}

/// Deletes `polyclave/<runId>` in the project repository and `agent/<runId>/a<n>`
/// in the mirror for every Run whose commits a confirmed merge contains.
///
/// Failures are logged and recorded in the store and returned report; this
/// function never fails the merge.
pub fn cleanup_after_confirmed_merge(store: &Store, gate: &PrGateDto) -> BranchCleanupReport {
    let mut report = BranchCleanupReport::default();
    if gate.status != PrGateStatus::Merged {
        return report;
    }
    let primary_run = match store.run_cleanup_info(&gate.run_id) {
        Ok(Some(run)) => run,
        Ok(None) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(gate.run_id.clone()),
                ref_name: None,
                detail: "run not found for merged gate".to_owned(),
            });
            log_report(&format!("gate {}", gate.id), &report);
            return report;
        }
        Err(err) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(gate.run_id.clone()),
                ref_name: None,
                detail: format!("failed to load run for merged gate: {err}"),
            });
            log_report(&format!("gate {}", gate.id), &report);
            return report;
        }
    };
    let repo_raw = PathBuf::from(&primary_run.repo_cwd);
    if !repo_raw.is_dir() {
        report.errors.push(CleanupErrorEntry {
            repo_kind: "project".to_owned(),
            run_id: Some(gate.run_id.clone()),
            ref_name: None,
            detail: format!("project directory does not exist: {}", repo_raw.display()),
        });
        log_report(&format!("gate {}", gate.id), &report);
        return report;
    }
    let repo_cwd = canonical_real_path(&repo_raw).unwrap_or(repo_raw);
    let repo_str = repo_cwd.to_string_lossy().into_owned();
    let git = match resolve_cli_binary(Path::new("git")) {
        Ok(git) => git,
        Err(err) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(gate.run_id.clone()),
                ref_name: None,
                detail: format!("git binary unavailable: {err}"),
            });
            record_merge_report(store, &gate.id, &repo_str, &report);
            return report;
        }
    };

    let project_checked_out = match checked_out_branches(&git, &repo_cwd) {
        Ok(set) => set,
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(gate.run_id.clone()),
                ref_name: None,
                detail,
            });
            record_merge_report(store, &gate.id, &repo_str, &report);
            return report;
        }
    };
    let project_polyclave_refs = match list_refs_with_tips(&git, &repo_cwd, "refs/heads/polyclave/")
    {
        Ok(refs) => refs,
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(gate.run_id.clone()),
                ref_name: None,
                detail,
            });
            record_merge_report(store, &gate.id, &repo_str, &report);
            return report;
        }
    };

    let reason = format!("merged in gate {}", gate.id);
    let ctx = CleanupContext {
        git: &git,
        repo_cwd: &repo_cwd,
        reason: &reason,
        project_checked_out: &project_checked_out,
        project_polyclave_refs: &project_polyclave_refs,
    };
    match gate.kind {
        PrGateKind::PerRun => {
            cleanup_single_merged_run(&ctx, &primary_run, &gate.head_sha, &mut report);
        }
        PrGateKind::JobBranch => {
            let merged_sha = gate.merged_sha.as_deref().unwrap_or(&gate.head_sha);
            let merged_commits = match rev_list_range(&git, &repo_cwd, &gate.base_sha, merged_sha) {
                Ok(commits) => commits,
                Err(detail) => {
                    report.errors.push(CleanupErrorEntry {
                        repo_kind: "project".to_owned(),
                        run_id: Some(gate.run_id.clone()),
                        ref_name: None,
                        detail,
                    });
                    record_merge_report(store, &gate.id, &repo_str, &report);
                    return report;
                }
            };
            let ticket_runs = match store.runs_for_ticket_cleanup(&gate.ticket_id) {
                Ok(runs) => runs,
                Err(err) => {
                    report.errors.push(CleanupErrorEntry {
                        repo_kind: "project".to_owned(),
                        run_id: Some(gate.run_id.clone()),
                        ref_name: None,
                        detail: format!("failed to query ticket runs: {err}"),
                    });
                    record_merge_report(store, &gate.id, &repo_str, &report);
                    return report;
                }
            };
            for run in &ticket_runs {
                cleanup_ticket_run_after_job_merge(
                    &ctx,
                    run,
                    merged_sha,
                    &merged_commits,
                    &mut report,
                );
            }
        }
    }

    record_merge_report(store, &gate.id, &repo_str, &report);
    report
}

fn record_merge_report(store: &Store, gate_id: &str, repo_str: &str, report: &BranchCleanupReport) {
    log_report(&format!("gate {gate_id}"), report);
    if let Ok(value) = serde_json::to_value(report) {
        if let Err(err) = store.record_merge_branch_cleanup(gate_id, repo_str, &value) {
            eprintln!("failed to record merge branch cleanup for {gate_id}: {err}");
        }
    }
}

#[derive(Clone, Copy)]
struct CleanupContext<'a> {
    git: &'a Path,
    repo_cwd: &'a Path,
    reason: &'a str,
    project_checked_out: &'a HashSet<String>,
    project_polyclave_refs: &'a BTreeMap<String, String>,
}

fn cleanup_single_merged_run(
    ctx: &CleanupContext<'_>,
    run: &RunCleanupInfo,
    gate_head_sha: &str,
    report: &mut BranchCleanupReport,
) {
    if !is_valid_run_id(&run.id) {
        report.errors.push(CleanupErrorEntry {
            repo_kind: "project".to_owned(),
            run_id: Some(run.id.clone()),
            ref_name: None,
            detail: "invalid run id".to_owned(),
        });
        return;
    }
    if matches!(
        run.status,
        RunStatus::Pending | RunStatus::Running | RunStatus::NeedsReview
    ) {
        let poly_ref = format!("refs/heads/polyclave/{}", run.id);
        if let Some(tip) = ctx.project_polyclave_refs.get(&poly_ref) {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run.id.clone()),
                ref_name: poly_ref,
                tip_sha: Some(tip.clone()),
                reason: format!("run status is {}", status_slug(run.status)),
            });
        }
        return;
    }
    let poly_ref = format!("refs/heads/polyclave/{}", run.id);
    let mirror = Path::new(&run.mirror_remote);
    let mut keep_mirror_reason: Option<&'static str> = None;
    if let Some(tip_sha) = ctx.project_polyclave_refs.get(&poly_ref) {
        if ctx.project_checked_out.contains(&poly_ref) {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run.id.clone()),
                ref_name: poly_ref,
                tip_sha: Some(tip_sha.clone()),
                reason: "checked out in a worktree".to_owned(),
            });
            keep_mirror_reason = Some("checked out in a worktree");
        } else {
            let mirror_ancestor =
                mirror.is_dir() && is_ancestor(ctx.git, mirror, tip_sha, gate_head_sha);
            let repo_ancestor = is_ancestor(ctx.git, ctx.repo_cwd, tip_sha, gate_head_sha);
            if tip_sha == gate_head_sha || mirror_ancestor || repo_ancestor {
                match safe_delete_ref(
                    ctx.git,
                    ctx.repo_cwd,
                    &poly_ref,
                    tip_sha,
                    ctx.project_checked_out,
                ) {
                    Ok(()) => report.deleted.push(DeletedRefEntry {
                        repo_kind: "project".to_owned(),
                        run_id: Some(run.id.clone()),
                        ref_name: poly_ref,
                        old_sha: tip_sha.clone(),
                        reason: ctx.reason.to_owned(),
                    }),
                    Err(detail) => {
                        report.errors.push(CleanupErrorEntry {
                            repo_kind: "project".to_owned(),
                            run_id: Some(run.id.clone()),
                            ref_name: Some(poly_ref.clone()),
                            detail,
                        });
                        report.kept.push(KeptRefEntry {
                            repo_kind: "project".to_owned(),
                            run_id: Some(run.id.clone()),
                            ref_name: poly_ref,
                            tip_sha: Some(tip_sha.clone()),
                            reason: "delete failed".to_owned(),
                        });
                        keep_mirror_reason = Some("project branch delete failed");
                    }
                }
            } else {
                report.kept.push(KeptRefEntry {
                    repo_kind: "project".to_owned(),
                    run_id: Some(run.id.clone()),
                    ref_name: poly_ref,
                    tip_sha: Some(tip_sha.clone()),
                    reason: "branch tip has unmerged commits".to_owned(),
                });
                keep_mirror_reason = Some("branch tip has unmerged commits");
            }
        }
    }
    if let Some(keep_reason) = keep_mirror_reason {
        keep_mirror_attempt_refs(ctx.git, mirror, &run.id, keep_reason, report);
    } else {
        delete_mirror_attempt_refs(ctx.git, mirror, &run.id, ctx.reason, report);
    }
}

fn cleanup_ticket_run_after_job_merge(
    ctx: &CleanupContext<'_>,
    run: &RunCleanupInfo,
    merged_sha: &str,
    merged_commits: &HashSet<String>,
    report: &mut BranchCleanupReport,
) {
    if !is_valid_run_id(&run.id) {
        return;
    }
    let poly_ref = format!("refs/heads/polyclave/{}", run.id);
    let mirror = Path::new(&run.mirror_remote);
    if matches!(
        run.status,
        RunStatus::Pending | RunStatus::Running | RunStatus::NeedsReview
    ) {
        let keep_reason = format!("run status is {}", status_slug(run.status));
        if let Some(tip) = ctx.project_polyclave_refs.get(&poly_ref) {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run.id.clone()),
                ref_name: poly_ref,
                tip_sha: Some(tip.clone()),
                reason: keep_reason.clone(),
            });
        }
        keep_mirror_attempt_refs(ctx.git, mirror, &run.id, &keep_reason, report);
        return;
    }

    let result_in_merge = run
        .result_sha
        .as_deref()
        .is_some_and(|sha| merged_commits.contains(sha));

    if let Some(tip_sha) = ctx.project_polyclave_refs.get(&poly_ref) {
        if ctx.project_checked_out.contains(&poly_ref) {
            let keep_reason = "checked out in a worktree";
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run.id.clone()),
                ref_name: poly_ref,
                tip_sha: Some(tip_sha.clone()),
                reason: keep_reason.to_owned(),
            });
            keep_mirror_attempt_refs(ctx.git, mirror, &run.id, keep_reason, report);
            return;
        }
        match cherry_status(ctx.git, ctx.repo_cwd, merged_sha, tip_sha) {
            Ok(CherryStatus::AllMinus) => {
                delete_project_and_mirror(ctx, mirror, &run.id, &poly_ref, tip_sha, report);
            }
            Ok(CherryStatus::Empty) => {
                // `tip_sha` is an ancestor of `merged_sha`. Confirm that any recorded
                // `result_sha` for this Run is also in the merge (or cherry-merged)
                // so a Run whose result never landed isn't pruned because `polyclave/<runId>`
                // stayed at an older base commit.
                let result_merged = result_in_merge
                    || match run.result_sha.as_deref() {
                        None => true,
                        Some(res_sha) => {
                            matches!(
                                cherry_status(ctx.git, ctx.repo_cwd, merged_sha, res_sha),
                                Ok(CherryStatus::AllMinus | CherryStatus::Empty)
                            )
                        }
                    };
                if result_merged {
                    delete_project_and_mirror(ctx, mirror, &run.id, &poly_ref, tip_sha, report);
                } else {
                    report.kept.push(KeptRefEntry {
                        repo_kind: "project".to_owned(),
                        run_id: Some(run.id.clone()),
                        ref_name: poly_ref,
                        tip_sha: Some(tip_sha.clone()),
                        reason: "unmerged".to_owned(),
                    });
                    keep_mirror_attempt_refs(ctx.git, mirror, &run.id, "unmerged", report);
                }
            }
            Ok(CherryStatus::HasPlus) => {
                report.kept.push(KeptRefEntry {
                    repo_kind: "project".to_owned(),
                    run_id: Some(run.id.clone()),
                    ref_name: poly_ref,
                    tip_sha: Some(tip_sha.clone()),
                    reason: "unmerged".to_owned(),
                });
                keep_mirror_attempt_refs(ctx.git, mirror, &run.id, "unmerged", report);
            }
            Err(detail) => {
                report.errors.push(CleanupErrorEntry {
                    repo_kind: "project".to_owned(),
                    run_id: Some(run.id.clone()),
                    ref_name: Some(poly_ref.clone()),
                    detail,
                });
                report.kept.push(KeptRefEntry {
                    repo_kind: "project".to_owned(),
                    run_id: Some(run.id.clone()),
                    ref_name: poly_ref,
                    tip_sha: Some(tip_sha.clone()),
                    reason: "git cherry failed".to_owned(),
                });
                keep_mirror_attempt_refs(ctx.git, mirror, &run.id, "git cherry failed", report);
            }
        }
    } else if result_in_merge {
        delete_mirror_attempt_refs(ctx.git, mirror, &run.id, ctx.reason, report);
    } else {
        keep_mirror_attempt_refs(ctx.git, mirror, &run.id, "unmerged", report);
    }
}

fn delete_project_and_mirror(
    ctx: &CleanupContext<'_>,
    mirror: &Path,
    run_id: &str,
    poly_ref: &str,
    tip_sha: &str,
    report: &mut BranchCleanupReport,
) {
    match safe_delete_ref(
        ctx.git,
        ctx.repo_cwd,
        poly_ref,
        tip_sha,
        ctx.project_checked_out,
    ) {
        Ok(()) => {
            report.deleted.push(DeletedRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: poly_ref.to_owned(),
                old_sha: tip_sha.to_owned(),
                reason: ctx.reason.to_owned(),
            });
            delete_mirror_attempt_refs(ctx.git, mirror, run_id, ctx.reason, report);
        }
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: Some(poly_ref.to_owned()),
                detail,
            });
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: poly_ref.to_owned(),
                tip_sha: Some(tip_sha.to_owned()),
                reason: "delete failed".to_owned(),
            });
            keep_mirror_attempt_refs(
                ctx.git,
                mirror,
                run_id,
                "project branch delete failed",
                report,
            );
        }
    }
}

/// Runs the one-time `polyclave/*` branch cleanup for every project known in
/// the store that has not yet been cleaned up.
pub fn run_one_time_cleanup_all_projects(store: &Store) -> Vec<(String, BranchCleanupReport)> {
    let repos = match store.distinct_project_repos_for_cleanup() {
        Ok(repos) => repos,
        Err(err) => {
            eprintln!("one-time branch cleanup could not list projects: {err}");
            return Vec::new();
        }
    };
    let mut seen = HashSet::new();
    let mut results = Vec::new();
    for raw in repos {
        let path = PathBuf::from(&raw);
        let canonical = canonical_real_path(&path).unwrap_or(path);
        if !seen.insert(canonical.clone()) {
            continue;
        }
        if let Some(report) = run_one_time_cleanup_for_project(store, &canonical) {
            results.push((canonical.to_string_lossy().into_owned(), report));
        }
    }
    results
}

/// Runs the one-time `polyclave/*` branch cleanup for `repo_cwd` if it has not
/// yet been recorded in the store. Returns `None` when already run or when the
/// repository cannot be inspected.
pub fn run_one_time_cleanup_for_project(
    store: &Store,
    repo_cwd: &Path,
) -> Option<BranchCleanupReport> {
    let repo_real = canonical_real_path(repo_cwd).unwrap_or_else(|_| repo_cwd.to_path_buf());
    let repo_str = repo_real.to_string_lossy().into_owned();
    match store.has_project_branch_cleanup(&repo_str) {
        Ok(true) => return None,
        Ok(false) => {}
        Err(err) => {
            eprintln!("one-time branch cleanup check failed for {repo_str}: {err}");
            return None;
        }
    }
    if !repo_real.is_dir() {
        return None;
    }
    let git = match resolve_cli_binary(Path::new("git")) {
        Ok(git) => git,
        Err(err) => {
            eprintln!("one-time branch cleanup git lookup failed: {err}");
            return None;
        }
    };
    let checked_out = match checked_out_branches(&git, &repo_real) {
        Ok(set) => set,
        Err(err) => {
            eprintln!("one-time branch cleanup worktree check failed for {repo_str}: {err}");
            return None;
        }
    };
    let polyclave_refs = match list_refs_with_tips(&git, &repo_real, "refs/heads/polyclave/") {
        Ok(refs) => refs,
        Err(err) => {
            eprintln!("one-time branch cleanup ref listing failed for {repo_str}: {err}");
            return None;
        }
    };
    let runs_list = match store.runs_for_repo_cleanup(&repo_str) {
        Ok(runs) => runs,
        Err(err) => {
            eprintln!("one-time branch cleanup run query failed for {repo_str}: {err}");
            return None;
        }
    };
    let mut runs_map: HashMap<String, RunCleanupInfo> =
        runs_list.into_iter().map(|r| (r.id.clone(), r)).collect();
    let main_ref = resolve_main_ref(&git, &repo_real);

    let empty_refs = BTreeMap::new();
    let ctx = CleanupContext {
        git: &git,
        repo_cwd: &repo_real,
        reason: "",
        project_checked_out: &checked_out,
        project_polyclave_refs: &empty_refs,
    };
    let mut report = BranchCleanupReport::default();
    for (ref_name, tip_sha) in polyclave_refs {
        let Some(run_id) = exact_polyclave_run_id(&ref_name) else {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: None,
                ref_name,
                tip_sha: Some(tip_sha),
                reason: "does not match refs/heads/polyclave/<runId>".to_owned(),
            });
            continue;
        };
        let run_opt = match runs_map.get(run_id) {
            Some(r) => Some(r.clone()),
            None => match store.run_cleanup_info(run_id) {
                Ok(Some(r)) => {
                    runs_map.insert(run_id.to_owned(), r.clone());
                    Some(r)
                }
                Ok(None) => None,
                Err(err) => {
                    report.errors.push(CleanupErrorEntry {
                        repo_kind: "project".to_owned(),
                        run_id: Some(run_id.to_owned()),
                        ref_name: Some(ref_name.clone()),
                        detail: format!("failed to query run: {err}"),
                    });
                    report.kept.push(KeptRefEntry {
                        repo_kind: "project".to_owned(),
                        run_id: Some(run_id.to_owned()),
                        ref_name: ref_name.clone(),
                        tip_sha: Some(tip_sha.clone()),
                        reason: "run lookup failed".to_owned(),
                    });
                    continue;
                }
            },
        };
        let Some(run) = run_opt else {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: ref_name.clone(),
                tip_sha: Some(tip_sha.clone()),
                reason: "unknown run id".to_owned(),
            });
            continue;
        };
        if checked_out.contains(&ref_name) {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: ref_name.clone(),
                tip_sha: Some(tip_sha.clone()),
                reason: "checked out in a worktree".to_owned(),
            });
            continue;
        }
        if matches!(
            run.status,
            RunStatus::Pending | RunStatus::Running | RunStatus::NeedsReview
        ) {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: ref_name.clone(),
                tip_sha: Some(tip_sha.clone()),
                reason: format!("run status is {}", status_slug(run.status)),
            });
            continue;
        }
        let delete_reason = match run.status {
            RunStatus::Failed => Some("run failed".to_owned()),
            RunStatus::Interrupted => Some("run interrupted".to_owned()),
            RunStatus::Done => match main_ref.as_deref() {
                Some(main_r) => match cherry_status(&git, &repo_real, main_r, &tip_sha) {
                    Ok(CherryStatus::AllMinus | CherryStatus::Empty) => {
                        Some("merged in main (git cherry)".to_owned())
                    }
                    Ok(CherryStatus::HasPlus) => {
                        report.kept.push(KeptRefEntry {
                            repo_kind: "project".to_owned(),
                            run_id: Some(run_id.to_owned()),
                            ref_name: ref_name.clone(),
                            tip_sha: Some(tip_sha.clone()),
                            reason: "unmerged".to_owned(),
                        });
                        None
                    }
                    Err(detail) => {
                        report.errors.push(CleanupErrorEntry {
                            repo_kind: "project".to_owned(),
                            run_id: Some(run_id.to_owned()),
                            ref_name: Some(ref_name.clone()),
                            detail,
                        });
                        report.kept.push(KeptRefEntry {
                            repo_kind: "project".to_owned(),
                            run_id: Some(run_id.to_owned()),
                            ref_name: ref_name.clone(),
                            tip_sha: Some(tip_sha.clone()),
                            reason: "git cherry failed".to_owned(),
                        });
                        None
                    }
                },
                None => {
                    report.kept.push(KeptRefEntry {
                        repo_kind: "project".to_owned(),
                        run_id: Some(run_id.to_owned()),
                        ref_name: ref_name.clone(),
                        tip_sha: Some(tip_sha.clone()),
                        reason: "no main branch found".to_owned(),
                    });
                    None
                }
            },
            RunStatus::Pending | RunStatus::Running | RunStatus::NeedsReview => None,
        };
        if let Some(reason) = delete_reason {
            let run_ctx = CleanupContext {
                reason: &reason,
                ..ctx
            };
            delete_project_and_mirror(
                &run_ctx,
                Path::new(&run.mirror_remote),
                &run.id,
                &ref_name,
                &tip_sha,
                &mut report,
            );
        }
    }

    log_report(&format!("one-time {repo_str}"), &report);
    match serde_json::to_value(&report) {
        Ok(value) => match store.record_project_branch_cleanup(&repo_str, &value) {
            Ok(true) => Some(report),
            Ok(false) => None,
            Err(err) => {
                eprintln!("one-time branch cleanup failed to record report for {repo_str}: {err}");
                Some(report)
            }
        },
        Err(err) => {
            eprintln!("one-time branch cleanup failed to serialize report: {err}");
            Some(report)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        pr_gate::{
            approve_pr_gate, run_pr_gate, MirrorPusher, PrGateDeps, ReviewOutcome,
            ReviewWorktreeRequest, ReviewerExecutor, ReviewerSpec, RunPrGateRequest,
        },
        publish_origin::PublishTarget,
        scm::{
            BoxFuture, OpenPrRequest, PrChecksAndComments, PrState, PreflightReport,
            PullRequestInfo, ScmClient, ScmError, SubmitReviewRequest, SubmittedReview,
        },
        scm_observer::ScmObserver,
    };
    use polyclave_proto::{PrGateStatus, ReviewMode, ReviewVerdict, ScmPolicy, Vendor};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };

    fn git(dir: &Path, args: &[&str]) -> String {
        let git_bin = resolve_cli_binary(Path::new("git")).unwrap();
        let out = clean_git(&git_bin, dir).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "git {} failed in {}: {}",
            args.join(" "),
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn ref_exists(dir: &Path, full_ref: &str) -> bool {
        let git_bin = resolve_cli_binary(Path::new("git")).unwrap();
        clean_git(&git_bin, dir)
            .args(["show-ref", "--verify", "--quiet", full_ref])
            .status()
            .unwrap()
            .success()
    }

    fn init_scratch_repo(root: &Path, name: &str) -> (PathBuf, PathBuf, String) {
        let repo = root.join(name);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        git(&repo, &["init", "-b", "main", "--template="]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        std::fs::write(repo.join("src/lib.rs"), "pub fn base() {}\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "base"]);
        let base_sha = git(&repo, &["rev-parse", "HEAD"]);

        let mirror = root.join(format!("{name}-mirror.git"));
        std::fs::create_dir_all(&mirror).unwrap();
        git(&mirror, &["init", "--bare", "--template="]);
        git(
            &mirror,
            &[
                "fetch",
                "--no-tags",
                repo.to_str().unwrap(),
                "refs/heads/main:refs/heads/main",
            ],
        );
        let repo = canonical_real_path(&repo).unwrap();
        let mirror = canonical_real_path(&mirror).unwrap();
        (repo, mirror, base_sha)
    }

    #[allow(clippy::too_many_arguments)]
    fn make_commit_on(
        root: &Path,
        repo: &Path,
        mirror: &Path,
        from_sha: &str,
        file_rel: &str,
        content: &str,
        msg: &str,
        run_id: &str,
        attempt: u32,
        create_polyclave_branch: bool,
    ) -> String {
        let work = root.join(format!("work-{run_id}-a{attempt}"));
        let _ = std::fs::remove_dir_all(&work);
        git(
            root,
            &[
                "clone",
                "--no-checkout",
                repo.to_str().unwrap(),
                work.to_str().unwrap(),
            ],
        );
        git(&work, &["config", "user.name", "Test"]);
        git(&work, &["config", "user.email", "test@example.invalid"]);
        git(
            &work,
            &["fetch", "--no-tags", mirror.to_str().unwrap(), from_sha],
        );
        git(&work, &["checkout", "-B", "work", from_sha]);
        if let Some(parent) = work.join(file_rel).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(work.join(file_rel), content).unwrap();
        git(&work, &["add", file_rel]);
        git(
            &work,
            &[
                "commit",
                "-m",
                msg,
                "--trailer",
                &format!("Run-Id: {run_id}"),
            ],
        );
        let sha = git(&work, &["rev-parse", "HEAD"]);
        git(
            &work,
            &[
                "push",
                mirror.to_str().unwrap(),
                &format!("HEAD:refs/heads/agent/{run_id}/a{attempt}"),
            ],
        );
        if create_polyclave_branch {
            git(
                &work,
                &[
                    "push",
                    repo.to_str().unwrap(),
                    &format!("HEAD:refs/heads/polyclave/{run_id}"),
                ],
            );
        }
        let _ = std::fs::remove_dir_all(&work);
        sha
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_run(
        store: &Store,
        ticket_id: &str,
        run_id: &str,
        repo_cwd: &Path,
        mirror: &Path,
        base_sha: &str,
        result_sha: Option<&str>,
        status: &str,
    ) {
        let ticket_id = ticket_id.to_owned();
        let run_id = run_id.to_owned();
        let repo_str = repo_cwd.to_string_lossy().into_owned();
        let mirror_str = mirror.to_string_lossy().into_owned();
        let base_sha = base_sha.to_owned();
        let result_sha = result_sha.map(str::to_owned);
        let status = status.to_owned();
        store
            .write(move |db| {
                db.execute(
                    "INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','P','codex_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub',?1,'p','default','now')",
                    [&repo_str],
                )?;
                let worker = format!("w-{run_id}");
                db.execute(
                    "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,'Worker','worker',?2,'p','default','now')",
                    [&worker, &repo_str],
                )?;
                db.execute(
                    "INSERT OR IGNORE INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES(?1,'hub',?2,'Job','{}','explicit_user',10,1,'active','now','now')",
                    [&ticket_id, &repo_str],
                )?;
                match result_sha {
                    Some(res_sha) => db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,created_at,updated_at)
                         VALUES(?1,?2,'hub',?3,?1,?4,'codex','task',?5,'main',?6,?7,?8,'now','now')",
                        [&run_id, &ticket_id, &worker, &repo_str, &mirror_str, &base_sha, &res_sha, &status],
                    )?,
                    None => db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,result_sha,status,created_at,updated_at)
                         VALUES(?1,?2,'hub',?3,?1,?4,'codex','task',?5,'main',?6,NULL,?7,'now','now')",
                        [&run_id, &ticket_id, &worker, &repo_str, &mirror_str, &base_sha, &status],
                    )?,
                };
                Ok(())
            })
            .unwrap();
    }

    struct ApproveAllReviewer;
    impl ReviewerExecutor for ApproveAllReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<(), crate::Error> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            _req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome, crate::Error>> {
            Box::pin(async {
                Ok(ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: "## Callers\nOk.\n\n## Safety constraints\nOk.\n\n## Frequency claims\nOk.\n\nVERDICT: APPROVE".into(),
                })
            })
        }
    }

    struct NoopPusher;
    impl MirrorPusher for NoopPusher {
        fn confirm_review_base<'a>(
            &'a self,
            _target: &'a PublishTarget,
            _mirror_path: &'a Path,
            _base_branch: &'a str,
            _base_sha: &'a str,
        ) -> BoxFuture<'a, Result<(), crate::Error>> {
            Box::pin(async { Ok(()) })
        }
        fn push_verified_sha<'a>(
            &'a self,
            _target: &'a PublishTarget,
            _mirror_path: &'a Path,
            _sha: &'a str,
            _branch: &'a str,
            _expected_remote_tip: Option<&'a str>,
        ) -> BoxFuture<'a, Result<(), crate::Error>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct FakeMergeScm {
        head_sha: String,
        merged: AtomicBool,
        merge_calls: Mutex<Vec<String>>,
    }

    impl ScmClient for FakeMergeScm {
        fn preflight_repo<'a>(
            &'a self,
            _repo_slug: &'a str,
            _base_branch: &'a str,
            _policy: ScmPolicy,
        ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
            Box::pin(async {
                Ok(PreflightReport {
                    bot_login: "bot".into(),
                    reviewer_login: "rev".into(),
                    default_branch: "main".into(),
                    branch_protected: false,
                    approval_required: false,
                    required_approving_review_count: 0,
                    squash_merge_allowed: true,
                    merge_commit_allowed: true,
                    rebase_merge_allowed: true,
                    auto_merge_allowed: false,
                    passed: true,
                    issues: Vec::new(),
                })
            })
        }
        fn preflight_designated_merger<'a>(
            &'a self,
            _repo_slug: &'a str,
            _base_branch: &'a str,
            _merger_login: &'a str,
        ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
            Box::pin(async {
                Ok(PreflightReport {
                    bot_login: "bot".into(),
                    reviewer_login: "rev".into(),
                    default_branch: "main".into(),
                    branch_protected: false,
                    approval_required: false,
                    required_approving_review_count: 0,
                    squash_merge_allowed: true,
                    merge_commit_allowed: true,
                    rebase_merge_allowed: true,
                    auto_merge_allowed: false,
                    passed: true,
                    issues: Vec::new(),
                })
            })
        }
        fn open_or_find_pr<'a>(
            &'a self,
            _req: OpenPrRequest,
        ) -> BoxFuture<'a, Result<PullRequestInfo, ScmError>> {
            Box::pin(async {
                Ok(PullRequestInfo {
                    number: 7,
                    node_id: "PR_7".into(),
                    head_sha: self.head_sha.clone(),
                    state: "open".into(),
                    html_url: "https://example.invalid/pr/7".into(),
                    created: true,
                })
            })
        }
        fn submit_review<'a>(
            &'a self,
            _req: SubmitReviewRequest,
        ) -> BoxFuture<'a, Result<SubmittedReview, ScmError>> {
            Box::pin(async {
                Ok(SubmittedReview {
                    id: 1,
                    commit_id: self.head_sha.clone(),
                    state: "COMMENTED".into(),
                    html_url: "https://example.invalid/pr/7#review-1".into(),
                })
            })
        }
        fn enable_auto_merge<'a>(
            &'a self,
            _pr_node_id: &'a str,
            _expected_head_oid: &'a str,
        ) -> BoxFuture<'a, Result<(), ScmError>> {
            Box::pin(async { Ok(()) })
        }
        fn disable_auto_merge<'a>(
            &'a self,
            _pr_node_id: &'a str,
        ) -> BoxFuture<'a, Result<(), ScmError>> {
            Box::pin(async { Ok(()) })
        }
        fn get_pr_state<'a>(
            &'a self,
            _repo_slug: &'a str,
            _pr_number: u64,
        ) -> BoxFuture<'a, Result<PrState, ScmError>> {
            Box::pin(async {
                Ok(PrState {
                    number: 7,
                    node_id: "PR_7".into(),
                    state: if self.merged.load(Ordering::SeqCst) {
                        "closed".into()
                    } else {
                        "open".into()
                    },
                    merged: self.merged.load(Ordering::SeqCst),
                    merged_by: Some("merger".into()),
                    mergeable: Some(true),
                    mergeable_state: Some("clean".into()),
                    merge_state_status: Some("CLEAN".into()),
                    head_sha: self.head_sha.clone(),
                    auto_merge_enabled: false,
                    html_url: "https://example.invalid/pr/7".into(),
                })
            })
        }
        fn list_pr_checks_and_comments<'a>(
            &'a self,
            _repo_slug: &'a str,
            _pr_number: u64,
            _head_sha: &'a str,
        ) -> BoxFuture<'a, Result<PrChecksAndComments, ScmError>> {
            Box::pin(async {
                Ok(PrChecksAndComments {
                    check_runs: Vec::new(),
                    checks_complete: true,
                    comments: Vec::new(),
                    reviews: Vec::new(),
                })
            })
        }
        fn merge_pull_request<'a>(
            &'a self,
            pr_node_id: &'a str,
            _expected_head_oid: &'a str,
        ) -> BoxFuture<'a, Result<(), ScmError>> {
            self.merge_calls.lock().unwrap().push(pr_node_id.to_owned());
            self.merged.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
        fn merge_single_account<'a>(
            &'a self,
            _repo_slug: &'a str,
            pr_node_id: &'a str,
            _expected_head_oid: &'a str,
        ) -> BoxFuture<'a, Result<(), ScmError>> {
            self.merge_calls.lock().unwrap().push(pr_node_id.to_owned());
            self.merged.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn per_run_confirmed_merge_and_scm_observer_delete_run_branch_and_mirror_refs() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base_sha) = init_scratch_repo(&root, "repo-per-run");

        // Run A: merged via approve_pr_gate -> merge_immediately.
        let run_a = "ra1111111";
        let sha_a1 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/a.rs",
            "pub fn a1() {}\n",
            "a1",
            run_a,
            1,
            false,
        );
        let sha_a2 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &sha_a1,
            "src/a.rs",
            "pub fn a2() {}\n",
            "a2",
            run_a,
            2,
            true,
        );

        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store,
            "t-a",
            run_a,
            &repo,
            &mirror,
            &base_sha,
            Some(&sha_a2),
            "done",
        );
        // Create an unrelated branch `polyclave/notes` that must never be touched.
        git(&repo, &["branch", "polyclave/notes", &base_sha]);

        store
            .write(move |db| {
                polyclave_store::insert_run_origin_snapshot(
                    db,
                    run_a,
                    &polyclave_store::OriginSnapshot {
                        urls: vec!["https://github.com/org/repo.git".into()],
                        push_urls: Vec::new(),
                    },
                )
            })
            .unwrap();

        let scm = Arc::new(FakeMergeScm {
            head_sha: sha_a2.clone(),
            merged: AtomicBool::new(false),
            merge_calls: Mutex::new(Vec::new()),
        });
        let deps = PrGateDeps {
            store: store.clone(),
            scm: scm.clone(),
            reviewer: Arc::new(ApproveAllReviewer),
            worker_revise: None,
            pusher: Arc::new(NoopPusher),
            check_runner: None,
        };
        let gate_a = run_pr_gate(
            &deps,
            RunPrGateRequest {
                kind: PrGateKind::PerRun,
                scm_policy: ScmPolicy::SingleAccount,
                merger_login: None,
                review_mode: Some(ReviewMode::DailyHeterogeneous),
                max_revise_rounds: None,
                run_id: run_a.into(),
                hub_session_id: Some("hub".into()),
                repo_cwd: Some(repo.clone()),
                cargo_target_dir: None,
                mirror_path: mirror.clone(),
                repo_slug: "org/repo".into(),
                branch: format!("polyclave/{run_a}"),
                base_branch: "main".into(),
                base_sha: base_sha.clone(),
                head_sha: sha_a2.clone(),
                pr_title: "Run A".into(),
                pr_body: String::new(),
                touched_paths: vec!["src/**".into()],
                is_high_risk: false,
                reviewers: vec![ReviewerSpec {
                    vendor: Vendor::Claude,
                    model: "claude-sonnet-4-6".into(),
                    reasoning_effort: None,
                }],
                work_list: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(gate_a.status, PrGateStatus::AwaitingHumanApproval);
        assert!(ref_exists(&repo, &format!("refs/heads/polyclave/{run_a}")));
        assert!(ref_exists(&mirror, &format!("refs/heads/agent/{run_a}/a1")));
        assert!(ref_exists(&mirror, &format!("refs/heads/agent/{run_a}/a2")));

        let merged_a = approve_pr_gate(&deps, &gate_a.id, &sha_a2, Some("hub"))
            .await
            .unwrap();
        assert_eq!(merged_a.status, PrGateStatus::Merged);
        assert!(!ref_exists(&repo, &format!("refs/heads/polyclave/{run_a}")));
        assert!(!ref_exists(
            &mirror,
            &format!("refs/heads/agent/{run_a}/a1")
        ));
        assert!(!ref_exists(
            &mirror,
            &format!("refs/heads/agent/{run_a}/a2")
        ));
        assert!(ref_exists(&repo, "refs/heads/polyclave/notes"));
        assert!(ref_exists(&repo, "refs/heads/main"));

        // Run B: merged via ScmObserver::poll_once (DesignatedMerger).
        let run_b = "rb2222222";
        let sha_b = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/b.rs",
            "pub fn b() {}\n",
            "b",
            run_b,
            1,
            true,
        );
        seed_run(
            &store,
            "t-b",
            run_b,
            &repo,
            &mirror,
            &base_sha,
            Some(&sha_b),
            "done",
        );
        let gate_b = store
            .create_pr_gate_with_policy(
                polyclave_store::NewPrGate {
                    run_id: run_b.into(),
                    repo_slug: "org/repo".into(),
                    branch: format!("polyclave/{run_b}"),
                    base_sha: base_sha.clone(),
                    head_sha: sha_b.clone(),
                    touched_paths: vec!["src/**".into()],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::DesignatedMerger),
                Some("merger".into()),
            )
            .unwrap();
        store
            .record_pr_opened(&gate_b.id, 7, "https://example.invalid/pr/7")
            .unwrap();
        store
            .set_pr_gate_status(&gate_b.id, PrGateStatus::AwaitingMerger)
            .unwrap();

        // Run C: checked out in a second worktree; must survive even after merge.
        let run_c = "rc3333333";
        let sha_c = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/c.rs",
            "pub fn c() {}\n",
            "c",
            run_c,
            1,
            true,
        );
        seed_run(
            &store,
            "t-c",
            run_c,
            &repo,
            &mirror,
            &base_sha,
            Some(&sha_c),
            "done",
        );
        let wt_c = root.join("wt-c");
        git(
            &repo,
            &[
                "worktree",
                "add",
                wt_c.to_str().unwrap(),
                &format!("polyclave/{run_c}"),
            ],
        );
        let gate_c = store
            .create_pr_gate_with_policy(
                polyclave_store::NewPrGate {
                    run_id: run_c.into(),
                    repo_slug: "org/repo".into(),
                    branch: format!("polyclave/{run_c}"),
                    base_sha: base_sha.clone(),
                    head_sha: sha_c.clone(),
                    touched_paths: vec!["src/**".into()],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::DesignatedMerger),
                Some("merger".into()),
            )
            .unwrap();
        store
            .record_pr_opened(&gate_c.id, 8, "https://example.invalid/pr/8")
            .unwrap();
        store
            .set_pr_gate_status(&gate_c.id, PrGateStatus::AwaitingMerger)
            .unwrap();

        struct MultiPrScm(HashMap<u64, String>);
        impl ScmClient for MultiPrScm {
            fn preflight_repo<'a>(
                &'a self,
                _: &'a str,
                _: &'a str,
                _: ScmPolicy,
            ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
                unreachable!()
            }
            fn preflight_designated_merger<'a>(
                &'a self,
                _: &'a str,
                _: &'a str,
                _: &'a str,
            ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
                unreachable!()
            }
            fn open_or_find_pr<'a>(
                &'a self,
                _: OpenPrRequest,
            ) -> BoxFuture<'a, Result<PullRequestInfo, ScmError>> {
                unreachable!()
            }
            fn submit_review<'a>(
                &'a self,
                _: SubmitReviewRequest,
            ) -> BoxFuture<'a, Result<SubmittedReview, ScmError>> {
                unreachable!()
            }
            fn enable_auto_merge<'a>(
                &'a self,
                _: &'a str,
                _: &'a str,
            ) -> BoxFuture<'a, Result<(), ScmError>> {
                unreachable!()
            }
            fn disable_auto_merge<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<(), ScmError>> {
                unreachable!()
            }
            fn get_pr_state<'a>(
                &'a self,
                _: &'a str,
                pr_number: u64,
            ) -> BoxFuture<'a, Result<PrState, ScmError>> {
                let head = self.0.get(&pr_number).cloned().unwrap();
                Box::pin(async move {
                    Ok(PrState {
                        number: pr_number,
                        node_id: format!("PR_{pr_number}"),
                        state: "closed".into(),
                        merged: true,
                        merged_by: Some("merger".into()),
                        mergeable: Some(true),
                        mergeable_state: Some("clean".into()),
                        merge_state_status: Some("CLEAN".into()),
                        head_sha: head,
                        auto_merge_enabled: false,
                        html_url: format!("https://example.invalid/pr/{pr_number}"),
                    })
                })
            }
            fn list_pr_checks_and_comments<'a>(
                &'a self,
                _: &'a str,
                _: u64,
                _: &'a str,
            ) -> BoxFuture<'a, Result<PrChecksAndComments, ScmError>> {
                Box::pin(async {
                    Ok(PrChecksAndComments {
                        check_runs: Vec::new(),
                        checks_complete: true,
                        comments: Vec::new(),
                        reviews: Vec::new(),
                    })
                })
            }
            fn merge_pull_request<'a>(
                &'a self,
                _: &'a str,
                _: &'a str,
            ) -> BoxFuture<'a, Result<(), ScmError>> {
                unreachable!()
            }
            fn merge_single_account<'a>(
                &'a self,
                _: &'a str,
                _: &'a str,
                _: &'a str,
            ) -> BoxFuture<'a, Result<(), ScmError>> {
                unreachable!()
            }
        }

        let observer_scm = Arc::new(MultiPrScm(HashMap::from([(7, sha_b), (8, sha_c)])));
        let events = ScmObserver::new(store.clone(), observer_scm)
            .poll_once()
            .await
            .unwrap();
        assert_eq!(events.len(), 2);
        assert!(!ref_exists(&repo, &format!("refs/heads/polyclave/{run_b}")));
        assert!(!ref_exists(
            &mirror,
            &format!("refs/heads/agent/{run_b}/a1")
        ));
        assert!(ref_exists(&repo, &format!("refs/heads/polyclave/{run_c}")));
        assert!(ref_exists(&mirror, &format!("refs/heads/agent/{run_c}/a1")));

        let cleanups = store.list_merge_branch_cleanups().unwrap();
        let report_c: BranchCleanupReport = serde_json::from_value(
            cleanups
                .into_iter()
                .find(|r| r.gate_id == gate_c.id)
                .unwrap()
                .report,
        )
        .unwrap();
        assert!(report_c
            .kept
            .iter()
            .any(|k| k.ref_name == format!("refs/heads/polyclave/{run_c}")
                && k.reason.contains("worktree")));

        git(
            &repo,
            &["worktree", "remove", "--force", wt_c.to_str().unwrap()],
        );
    }

    #[test]
    fn job_branch_confirmed_merge_deletes_merged_and_cherry_merged_and_keeps_unmerged_and_checked_out(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base_sha) = init_scratch_repo(&root, "repo-jb");

        // r1: directly in base..head
        let r1 = "r11111111";
        let c1 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/one.rs",
            "pub fn one() {}\n",
            "one",
            r1,
            1,
            true,
        );

        // r2: created from base_sha, then cherry-picked on top of c1 (different SHA, same patch!)
        let r2 = "r22222222";
        let _c2_a1 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/two.rs",
            "pub fn two_wip() {}\n",
            "two a1",
            r2,
            1,
            false,
        );
        let c2_orig = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/two.rs",
            "pub fn two() {}\n",
            "two",
            r2,
            2,
            true,
        );

        // Cherry-pick c2_orig onto c1 -> lead/job head
        let work_jb = root.join("work-jb");
        git(
            &root,
            &[
                "clone",
                "--no-checkout",
                repo.to_str().unwrap(),
                work_jb.to_str().unwrap(),
            ],
        );
        git(&work_jb, &["config", "user.name", "Test"]);
        git(&work_jb, &["config", "user.email", "test@example.invalid"]);
        git(&work_jb, &["checkout", "-B", "lead/job", &c1]);
        git(
            &work_jb,
            &[
                "fetch",
                repo.to_str().unwrap(),
                &format!("refs/heads/polyclave/{r2}"),
            ],
        );
        git(&work_jb, &["cherry-pick", &c2_orig]);
        let job_head = git(&work_jb, &["rev-parse", "HEAD"]);
        git(
            &work_jb,
            &["push", repo.to_str().unwrap(), "HEAD:refs/heads/lead/job"],
        );
        let _ = std::fs::remove_dir_all(&work_jb);

        // r3: unmerged done Run on same ticket
        let r3 = "r33333333";
        let c3 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/three.rs",
            "pub fn three() {}\n",
            "three",
            r3,
            1,
            true,
        );

        // r4: merged commit in base..head, but polyclave/r4 is checked out in a second worktree
        let r4 = "r44444444";
        git(&repo, &["branch", &format!("polyclave/{r4}"), &c1]);
        git(&mirror, &["branch", &format!("agent/{r4}/a1"), &c1]);
        let wt_r4 = root.join("wt-r4");
        git(
            &repo,
            &[
                "worktree",
                "add",
                wt_r4.to_str().unwrap(),
                &format!("polyclave/{r4}"),
            ],
        );

        // Fast-forward main to job_head
        git(&repo, &["checkout", "--detach", &job_head]);
        git(
            &repo,
            &["update-ref", "refs/heads/main", &job_head, &base_sha],
        );

        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store,
            "t-jb",
            r1,
            &repo,
            &mirror,
            &base_sha,
            Some(&c1),
            "done",
        );
        seed_run(
            &store,
            "t-jb",
            r2,
            &repo,
            &mirror,
            &base_sha,
            Some(&c2_orig),
            "done",
        );
        seed_run(
            &store,
            "t-jb",
            r3,
            &repo,
            &mirror,
            &base_sha,
            Some(&c3),
            "done",
        );
        seed_run(
            &store,
            "t-jb",
            r4,
            &repo,
            &mirror,
            &base_sha,
            Some(&c1),
            "done",
        );

        let gate = store
            .create_job_branch_pr_gate(
                polyclave_store::NewJobBranchPrGate {
                    run_id: r1.into(),
                    ticket_id: "t-jb".into(),
                    repo_slug: "local/repo-jb".into(),
                    job_branch: "lead/job".into(),
                    base_branch: "main".into(),
                    base_sha: base_sha.clone(),
                    head_sha: job_head.clone(),
                    touched_paths: vec!["src/**".into()],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::LocalOnly),
                None,
            )
            .unwrap();
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
            .unwrap();
        store.await_human_approval(&gate.id, &job_head).unwrap();
        let merged = store
            .record_local_job_branch_merged(&gate.id, &job_head, &job_head, "merged")
            .unwrap();

        let report = cleanup_after_confirmed_merge(&store, &merged);

        assert!(!ref_exists(&repo, &format!("refs/heads/polyclave/{r1}")));
        assert!(!ref_exists(&mirror, &format!("refs/heads/agent/{r1}/a1")));
        assert!(!ref_exists(&repo, &format!("refs/heads/polyclave/{r2}")));
        assert!(!ref_exists(&mirror, &format!("refs/heads/agent/{r2}/a1")));
        assert!(!ref_exists(&mirror, &format!("refs/heads/agent/{r2}/a2")));

        assert!(ref_exists(&repo, &format!("refs/heads/polyclave/{r3}")));
        assert!(ref_exists(&mirror, &format!("refs/heads/agent/{r3}/a1")));
        assert!(ref_exists(&repo, &format!("refs/heads/polyclave/{r4}")));
        assert!(ref_exists(&mirror, &format!("refs/heads/agent/{r4}/a1")));

        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r3) && k.reason == "unmerged"));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r4) && k.reason.contains("worktree")));

        git(
            &repo,
            &["worktree", "remove", "--force", wt_r4.to_str().unwrap()],
        );
    }

    #[test]
    fn one_time_cleanup_deletes_failed_interrupted_and_cherry_merged_keeps_rest_and_runs_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base_sha) = init_scratch_repo(&root, "repo-once");

        let r_fail = "rf1111111";
        let r_int = "ri2222222";
        let r_cherry = "rc3333333";
        let r_ff = "rf4444444";
        let r_unmerged = "ru5555555";
        let r_wt = "rw6666666";
        let r_running = "rr7777777";
        let r_pending = "rp8888888";
        let r_needs_review = "rn9999999";

        let c_fail = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/f.rs",
            "pub fn f() {}\n",
            "fail",
            r_fail,
            1,
            true,
        );
        let c_int = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/i.rs",
            "pub fn i() {}\n",
            "int",
            r_int,
            1,
            true,
        );
        let c_cherry = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/ch.rs",
            "pub fn ch() {}\n",
            "cherry",
            r_cherry,
            1,
            true,
        );
        let c_ff = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/ff.rs",
            "pub fn ff() {}\n",
            "ff",
            r_ff,
            1,
            true,
        );
        let c_unmerged = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/un.rs",
            "pub fn un() {}\n",
            "unmerged",
            r_unmerged,
            1,
            true,
        );
        let _c_wt = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/wt.rs",
            "pub fn wt() {}\n",
            "wt",
            r_wt,
            1,
            true,
        );
        let _c_run = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/rn.rs",
            "pub fn rn() {}\n",
            "run",
            r_running,
            1,
            true,
        );
        let _c_pend = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/pd.rs",
            "pub fn pd() {}\n",
            "pend",
            r_pending,
            1,
            true,
        );
        let _c_rev = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/nr.rs",
            "pub fn nr() {}\n",
            "rev",
            r_needs_review,
            1,
            true,
        );

        // Advance main to include c_ff (ff) and a cherry-pick of c_cherry.
        git(&repo, &["merge", "--ff-only", &c_ff]);
        git(&repo, &["cherry-pick", &c_cherry]);

        // Check out r_wt in a second worktree (even though its run is failed).
        let wt_dir = root.join("wt-fail");
        git(
            &repo,
            &[
                "worktree",
                "add",
                wt_dir.to_str().unwrap(),
                &format!("polyclave/{r_wt}"),
            ],
        );

        // Also create an unknown-run branch and a non-exact-shape branch.
        git(&repo, &["branch", "polyclave/unknown99", &base_sha]);
        git(&repo, &["branch", "polyclave/nested/extra", &base_sha]);

        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store, "t1", r_fail, &repo, &mirror, &base_sha, None, "failed",
        );
        seed_run(
            &store,
            "t1",
            r_int,
            &repo,
            &mirror,
            &base_sha,
            None,
            "interrupted",
        );
        seed_run(
            &store,
            "t1",
            r_cherry,
            &repo,
            &mirror,
            &base_sha,
            Some(&c_cherry),
            "done",
        );
        seed_run(
            &store,
            "t1",
            r_ff,
            &repo,
            &mirror,
            &base_sha,
            Some(&c_ff),
            "done",
        );
        seed_run(
            &store,
            "t1",
            r_unmerged,
            &repo,
            &mirror,
            &base_sha,
            Some(&c_unmerged),
            "done",
        );
        seed_run(
            &store, "t1", r_wt, &repo, &mirror, &base_sha, None, "failed",
        );
        seed_run(
            &store, "t1", r_running, &repo, &mirror, &base_sha, None, "running",
        );
        seed_run(
            &store, "t1", r_pending, &repo, &mirror, &base_sha, None, "pending",
        );
        seed_run(
            &store,
            "t1",
            r_needs_review,
            &repo,
            &mirror,
            &base_sha,
            None,
            "needs_review",
        );

        let ran = run_one_time_cleanup_all_projects(&store);
        assert_eq!(ran.len(), 1);
        let report = &ran[0].1;

        // Deleted branches and their mirror refs:
        for id in [r_fail, r_int, r_cherry, r_ff] {
            assert!(
                !ref_exists(&repo, &format!("refs/heads/polyclave/{id}")),
                "expected deleted: {id}"
            );
            assert!(
                !ref_exists(&mirror, &format!("refs/heads/agent/{id}/a1")),
                "expected mirror deleted: {id}"
            );
        }
        // Kept branches and their mirror refs:
        for id in [r_unmerged, r_wt, r_running, r_pending, r_needs_review] {
            assert!(
                ref_exists(&repo, &format!("refs/heads/polyclave/{id}")),
                "expected kept: {id}"
            );
            assert!(
                ref_exists(&mirror, &format!("refs/heads/agent/{id}/a1")),
                "expected mirror kept: {id}"
            );
        }
        assert!(ref_exists(&repo, "refs/heads/polyclave/unknown99"));
        assert!(ref_exists(&repo, "refs/heads/polyclave/nested/extra"));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r_unmerged) && k.reason == "unmerged"));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r_wt) && k.reason.contains("worktree")));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r_running) && k.reason.contains("running")));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r_pending) && k.reason.contains("pending")));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r_needs_review)
                && k.reason.contains("needs_review")));
        assert!(report.kept.iter().any(
            |k| k.ref_name == "refs/heads/polyclave/unknown99" && k.reason == "unknown run id"
        ));
        let _ = (c_fail, c_int);

        // Recorded in the store.
        assert!(store
            .has_project_branch_cleanup(repo.to_str().unwrap())
            .unwrap());
        assert!(store
            .project_branch_cleanup_report(repo.to_str().unwrap())
            .unwrap()
            .is_some());

        // Second run after adding another failed Run does NOTHING.
        let r_fail_2 = "rf9999999";
        let _ = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/f2.rs",
            "pub fn f2() {}\n",
            "fail2",
            r_fail_2,
            1,
            true,
        );
        seed_run(
            &store, "t1", r_fail_2, &repo, &mirror, &base_sha, None, "failed",
        );
        let second = run_one_time_cleanup_all_projects(&store);
        assert!(second.is_empty());
        assert!(ref_exists(
            &repo,
            &format!("refs/heads/polyclave/{r_fail_2}")
        ));

        git(
            &repo,
            &["worktree", "remove", "--force", wt_dir.to_str().unwrap()],
        );
    }

    #[test]
    fn safe_delete_ref_refuses_moved_sha_and_non_matching_refs() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, _mirror, base_sha) = init_scratch_repo(&root, "repo-cas");
        git(&repo, &["branch", "polyclave/r1", &base_sha]);

        let git_bin = resolve_cli_binary(Path::new("git")).unwrap();
        let empty = HashSet::new();
        let stale_sha = "0000000000000000000000000000000000000001";
        assert!(safe_delete_ref(
            &git_bin,
            &repo,
            "refs/heads/polyclave/r1",
            stale_sha,
            &empty
        )
        .is_err());
        assert!(ref_exists(&repo, "refs/heads/polyclave/r1"));

        assert_eq!(
            exact_polyclave_run_id("refs/heads/polyclave/r1234abcd"),
            Some("r1234abcd")
        );
        assert_eq!(
            exact_polyclave_run_id("refs/heads/polyclave/r1234abcd/extra"),
            None
        );
        assert_eq!(exact_polyclave_run_id("refs/heads/main"), None);
        assert!(exact_mirror_attempt_ref(
            "refs/heads/agent/r1234abcd/a1",
            "r1234abcd"
        ));
        assert!(!exact_mirror_attempt_ref(
            "refs/heads/agent/r1234abcd/a0",
            "r1234abcd"
        ));
        assert!(!exact_mirror_attempt_ref(
            "refs/heads/agent/r1234abcd/a1/sub",
            "r1234abcd"
        ));
        assert!(!exact_mirror_attempt_ref(
            "refs/heads/agent/r1234abcd/notes",
            "r1234abcd"
        ));
    }
}
