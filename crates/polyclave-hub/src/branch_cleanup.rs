//! Host branch and mirror-ref cleanup after confirmed merges and one-time
//! project startup maintenance.
//!
//! Safety invariants enforced on every path:
//! - Never touch remotes.
//! - Never delete any branch checked out in any worktree (`git worktree list --porcelain`
//!   plus `HEAD`).
//! - Never delete any ref not matching `refs/heads/polyclave/<runId>` (project),
//!   `refs/heads/agent/<runId>/a<n>` (mirror), or `refs/bases/<runId>` (mirror)
//!   for a Run ID known in the store. The one exception is the local
//!   `refs/heads/lead/<job>` of a job that GitHub merged, or whose journalled
//!   local merge is verified on its base branch, while it still points at the
//!   merged head.
//! - Delete atomically via `git update-ref --no-deref -d <ref> <oldsha>` so a
//!   concurrently moved ref is never deleted.
//! - Failures are logged and recorded in the report and never fail a merge.

use crate::pr_gate::clean_git;
use polyclave_core::mirror::MirrorManager;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unconfirmed_reason: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror_bases_pruned: bool,
    /// Stable Run IDs; the exact retained refs and tips are in kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_confirmation: Vec<String>,
}

impl BranchCleanupReport {
    // Kept, non-active outcomes need a human decision, not another age-based
    // sweep. Use exact owned references, never text from a diagnostic message.
    fn flag_unproven_results(&mut self, store: &Store, repo: &Path) {
        let mut seen = HashSet::new();
        for item in &self.kept {
            let Some(id) = item.run_id.as_deref() else {
                continue;
            };
            if !(exact_polyclave_run_id(&item.ref_name) == Some(id)
                || exact_mirror_attempt_ref(&item.ref_name, id)
                || exact_mirror_base_ref(&item.ref_name, id))
                || !seen.insert(id)
            {
                continue;
            }
            if store
                .run_cleanup_info(id)
                .ok()
                .flatten()
                .is_some_and(|run| {
                    owns_repository(&run, repo)
                        && !matches!(run.status, RunStatus::Pending | RunStatus::Running)
                })
            {
                self.pending_confirmation.push(id.to_owned());
            }
        }
        self.pending_confirmation.sort_unstable();
        self.pending_confirmation.dedup();
    }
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

fn exact_mirror_base_run_id(ref_name: &str) -> Option<&str> {
    let rest = ref_name.strip_prefix("refs/bases/")?;
    is_valid_run_id(rest).then_some(rest)
}

fn exact_mirror_base_ref(ref_name: &str, run_id: &str) -> bool {
    exact_mirror_base_run_id(ref_name) == Some(run_id)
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
    #[cfg(test)]
    {
        let mut counts = git_spawn_counts().lock().unwrap();
        *counts.entry(dir.to_path_buf()).or_default() += 1;
    }
    let mut cmd = clean_git(git, dir);
    cmd.env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args(args);
    cmd.output()
        .map_err(|err| format!("git {} failed to execute: {err}", args.join(" ")))
}

#[cfg(test)]
fn git_spawn_counts() -> &'static std::sync::Mutex<HashMap<PathBuf, usize>> {
    static COUNTS: std::sync::OnceLock<std::sync::Mutex<HashMap<PathBuf, usize>>> =
        std::sync::OnceLock::new();
    COUNTS.get_or_init(Default::default)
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

fn check_deletable_ref(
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
    if checked_out_branches(git, dir)?.contains(ref_name)
        || run_git(git, dir, &["symbolic-ref", "-q", ref_name])?
            .status
            .code()
            != Some(1)
    {
        return Err(format!("ref {ref_name} is in use or symbolic"));
    }
    let fmt = run_git(git, dir, &["check-ref-format", ref_name])?;
    if !fmt.status.success() {
        return Err(format!("invalid ref format: {ref_name}"));
    }
    Ok(())
}

fn safe_delete_ref(
    git: &Path,
    dir: &Path,
    ref_name: &str,
    old_sha: &str,
    checked_out: &HashSet<String>,
) -> std::result::Result<(), String> {
    check_deletable_ref(git, dir, ref_name, old_sha, checked_out)?;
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

// Patch equivalence is meaningful only for the unlanded linear range.
// git cherry silently omits merges, including their unique resolutions.
fn compare_landing(
    upstream: &str,
    head: &str,
    mut git: impl FnMut(&[&str]) -> Result<Output, String>,
) -> Result<CherryStatus, String> {
    if !is_valid_oid(upstream) || !is_valid_oid(head) {
        return Err("invalid delivery or result SHA".into());
    }
    let merges = git(&[
        "rev-list",
        "--merges",
        "--max-count=1",
        head,
        "--not",
        upstream,
        "--",
    ])?;
    if !merges.status.success() {
        return Err("could not verify result history".into());
    }
    if !merges.stdout.is_empty() {
        return Ok(CherryStatus::HasPlus);
    }
    let out = git(&["cherry", upstream, head])?;
    if !out.status.success() {
        return Err(format!(
            "git cherry failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    parse_cherry_output(&out.stdout)
}

fn cherry_status(
    git: &Path,
    repo: &Path,
    upstream: &str,
    head: &str,
) -> Result<CherryStatus, String> {
    compare_landing(upstream, head, |args| run_git(git, repo, args))
}

fn parse_cherry_output(bytes: &[u8]) -> std::result::Result<CherryStatus, String> {
    let stdout = String::from_utf8_lossy(bytes);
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

// The mirror and project can have different objects. Read the project's objects
// as an alternate without fetching or changing either repository.
fn mirror_cherry_status(
    git: &Path,
    repo: &Path,
    mirror: &Path,
    target_sha: &str,
    tip: &str,
) -> std::result::Result<CherryStatus, String> {
    let objects = run_git(
        git,
        repo,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ],
    )?;
    if !objects.status.success() {
        return Err("cannot locate project objects".to_owned());
    }
    let objects = String::from_utf8_lossy(&objects.stdout).trim().to_owned();
    compare_landing(target_sha, tip, |args| {
        clean_git(git, mirror)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &objects)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .args(args)
            .output()
            .map_err(|e| format!("git delivery check failed: {e}"))
    })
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

/// A delivery target is one object: a surviving local branch pinned to it, or
/// the head that GitHub merged. Never treat a branch that this same maintenance
/// pass may prune as proof.
struct Landing {
    proof: LandingProof,
    sha: String,
}

enum LandingProof {
    Branch(String),
    /// The settlement journal records this PR as merged at `sha`. A squash is
    /// another commit, which this repository may not have.
    HostedPr(u32),
}

impl Landing {
    fn resolve(
        git: &Path,
        repo: &Path,
        branch: &str,
        base: &str,
        expected: Option<&str>,
    ) -> Option<Self> {
        if branch.is_empty() || branch.starts_with("polyclave/") || branch.starts_with("agent/") {
            return None;
        }
        let reference = format!("refs/heads/{branch}");
        if !run_git(git, repo, &["check-ref-format", &reference])
            .ok()?
            .status
            .success()
            || run_git(git, repo, &["symbolic-ref", "-q", &reference])
                .ok()?
                .status
                .code()
                != Some(1)
        {
            return None;
        }
        let sha = list_refs_with_tips(git, repo, &reference)
            .ok()?
            .remove(&reference)?;
        if expected.is_some_and(|e| e != sha) || !is_ancestor(git, repo, base, &sha) {
            return None;
        }
        Some(Self {
            proof: LandingProof::Branch(reference),
            sha,
        })
    }

    fn for_job(git: &Path, repo: &Path, gate: &PrGateDto) -> Option<Self> {
        let merged = gate.merged_sha.as_deref()?;
        if gate.kind != PrGateKind::JobBranch
            || gate.status != PrGateStatus::Merged
            || merged != gate.head_sha
        {
            return None;
        }
        Self::resolve(
            git,
            repo,
            gate.base_branch.as_deref()?,
            &gate.base_sha,
            Some(merged),
        )
    }

    fn for_hosted_job(store: &Store, git: &Path, repo: &Path, gate: &PrGateDto) -> Option<Self> {
        let progress = store.gate_settlement(&gate.id).ok()??;
        let polyclave_store::Delivery::Hosted { pr, .. } = progress.delivery else {
            return None;
        };
        if gate.kind != PrGateKind::JobBranch
            || gate.status != PrGateStatus::Merged
            || gate.merged_sha.is_none()
            // Also proves that both commits are present.
            || !is_ancestor(git, repo, &gate.base_sha, &gate.head_sha)
        {
            return None;
        }
        Some(Self {
            proof: LandingProof::HostedPr(pr),
            sha: gate.head_sha.clone(),
        })
    }

    fn for_startup(store: &Store, git: &Path, repo: &Path, run: &RunCleanupInfo) -> Option<Self> {
        // A job may have been delivered somewhere other than the Run input.
        // No guessing between competing gates or incomplete legacy records.
        let jobs = store
            .read(|db| {
                let mut q = db.prepare(
                    "SELECT id FROM pr_gates WHERE (ticket_id=?1 AND kind='job_branch') OR run_id=?2 LIMIT 2",
                )?;
                let ids = q
                    .query_map([&run.ticket_id,&run.id], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(ids)
            })
            .ok()?;
        match jobs.as_slice() {
            [id] => Self::for_job(git, repo, &store.pr_gate(id).ok()?),
            [] if !run.base_branch.starts_with("lead/") => {
                Self::resolve(git, repo, &run.base_branch, &run.base_sha, None)
            }
            _ => None,
        }
    }

    fn check(&self, git: &Path, repo: &Path) -> Result<(), String> {
        let LandingProof::Branch(reference) = &self.proof else {
            return Ok(());
        };
        if list_refs_with_tips(git, repo, reference)?.get(reference) != Some(&self.sha)
            || run_git(git, repo, &["symbolic-ref", "-q", reference])?
                .status
                .code()
                != Some(1)
        {
            return Err("delivery target changed".into());
        }
        Ok(())
    }

    fn reason(&self, run: &RunCleanupInfo) -> String {
        let place = match &self.proof {
            LandingProof::Branch(reference) => reference.clone(),
            LandingProof::HostedPr(pr) => format!("GitHub PR #{pr}"),
        };
        format!(
            "merged in {place} at {} (git cherry), {}",
            self.sha,
            status_slug(run.status)
        )
    }

    fn delete_project(&self, git: &Path, repo: &Path, name: &str, tip: &str) -> Result<(), String> {
        if !is_valid_oid(tip)
            || exact_polyclave_run_id(name).is_none()
            || checked_out_branches(git, repo)?.contains(name)
        {
            return Err("project ref changed or in use".into());
        }
        self.delete_verified(git, repo, name, tip)
    }

    // In the project both refs can be compared in a single Git transaction.
    // Callers have checked that `name` is theirs to delete and not in use.
    fn delete_verified(
        &self,
        git: &Path,
        repo: &Path,
        name: &str,
        tip: &str,
    ) -> Result<(), String> {
        use std::io::Write;
        let mut child = clean_git(git, repo)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_NO_LAZY_FETCH", "1")
            .args(["update-ref", "--no-deref", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let verify = match &self.proof {
            LandingProof::Branch(reference) => format!("verify {reference} {}\n", self.sha),
            LandingProof::HostedPr(_) => String::new(),
        };
        let input = format!("{verify}delete {name} {tip}\n");
        let sent = child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(input.as_bytes());
        let status = child.wait_with_output().map_err(|e| e.to_string())?.status;
        if sent.is_err() || !status.success() {
            return Err("project ref or delivery target changed; keeping result".into());
        }
        Ok(())
    }
}

struct MirrorRefRule<'a> {
    prefix: String,
    mismatch_reason: &'a str,
    matches_exact: fn(&str, &str) -> bool,
}

#[allow(clippy::too_many_arguments)]
fn delete_matching_mirror_refs(
    git: &Path,
    mirror: &Path,
    mirror_checked_out: &HashSet<String>,
    run_id: &str,
    rule: &MirrorRefRule<'_>,
    reason: &str,
    report: &mut BranchCleanupReport,
    verified_tips: Option<&BTreeMap<String, String>>,
) {
    let refs = match list_refs_with_tips(git, mirror, &rule.prefix) {
        Ok(refs) => refs,
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "mirror".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: Some(rule.prefix.clone()),
                detail,
            });
            return;
        }
    };
    for (ref_name, tip_sha) in refs {
        if !(rule.matches_exact)(&ref_name, run_id) {
            report.kept.push(KeptRefEntry {
                repo_kind: "mirror".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name,
                tip_sha: Some(tip_sha),
                reason: rule.mismatch_reason.to_owned(),
            });
            continue;
        }
        if verified_tips.is_some_and(|tips| tips.get(&ref_name) != Some(&tip_sha)) {
            report.kept.push(KeptRefEntry {
                repo_kind: "mirror".into(),
                run_id: Some(run_id.into()),
                ref_name,
                tip_sha: Some(tip_sha),
                reason: "kept: ref changed after verification or baseline mismatch".into(),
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
        match safe_delete_ref(git, mirror, &ref_name, &tip_sha, mirror_checked_out) {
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

fn mirror_ref_rules(run_id: &str) -> [MirrorRefRule<'static>; 2] {
    [
        MirrorRefRule {
            prefix: format!("refs/heads/agent/{run_id}/"),
            mismatch_reason: "does not match refs/heads/agent/<runId>/a<n>",
            matches_exact: exact_mirror_attempt_ref,
        },
        MirrorRefRule {
            prefix: format!("refs/bases/{run_id}"),
            mismatch_reason: "does not match refs/bases/<runId>",
            matches_exact: exact_mirror_base_ref,
        },
    ]
}

fn delete_mirror_refs(
    ctx: &CleanupContext<'_>,
    run: &RunCleanupInfo,
    report: &mut BranchCleanupReport,
    verified_tips: &BTreeMap<String, String>,
) {
    let git = ctx.git;
    let run_id = &run.id;
    let mirror = Path::new(&run.mirror_remote);
    let reason = ctx.reason;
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
    delete_matching_mirror_refs(
        git,
        &mirror,
        &mirror_checked_out,
        run_id,
        &mirror_ref_rules(run_id)[0],
        reason,
        report,
        Some(verified_tips),
    );
    release_base(ctx, run, None, reason, report);
}

/// A result branch having landed does not mean the immutable retry base is
/// unreferenced. Recheck the current ledger, occupancy and *all* Attempt refs
/// on the actual mirror after deleting eligible tips, including for backfills.
fn check_base_release(
    store: &Store,
    git: &Path,
    repo: &Path,
    mirror: &Path,
    run: &RunCleanupInfo,
    tip: &str,
) -> Result<(), String> {
    if tip != run.base_sha
        || Path::new(&run.mirror_remote) != mirror
        || !owns_repository(run, repo)
        || store.run_cleanup_info(&run.id).ok().flatten().as_ref() != Some(run)
    {
        return Err("baseline or ownership changed".into());
    }
    if recovery_dependency(store, run) {
        return Err("recovery depends on this baseline".into());
    }
    let project = format!("refs/heads/polyclave/{}", run.id);
    let base = format!("refs/bases/{}", run.id);
    let prefix = format!("refs/heads/agent/{}/", run.id);
    let mirror_checked = checked_out_branches(git, mirror)?;
    if !list_refs_with_tips(git, repo, &project)?.is_empty()
        || checked_out_branches(git, repo)?.contains(&project)
        || mirror_checked.contains(&base)
        || mirror_checked.iter().any(|name| name.starts_with(&prefix))
        || !list_refs_with_tips(git, mirror, &prefix)?.is_empty()
    {
        return Err("kept: project or Attempt refs remain in use".into());
    }
    Ok(())
}

fn recovery_dependency(store: &Store, run: &RunCleanupInfo) -> bool {
    if !matches!(run.status, RunStatus::Done | RunStatus::Failed) {
        return true;
    }
    store
        .read(|db| {
            let clear: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM runs r
              WHERE r.id=?1 AND r.status IN ('done','failed')
                AND r.resolution IS NOT 'allow_retry'
                AND (r.observed_sha IS NULL OR r.observed_sha=r.result_sha)
                AND NOT EXISTS (SELECT 1 FROM attempts a WHERE a.run_id=r.id
                  AND a.status IN ('running','prepared','interrupted','cancelled'))
                AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.run_id=r.id
                  AND (t.status='running' OR t.writer_check='possible')))",
                [&run.id],
                |r| r.get(0),
            )?;
            Ok(!clear)
        })
        .unwrap_or(true)
}

fn keep_status(run: &RunCleanupInfo) -> String {
    match run.status {
        RunStatus::Interrupted => "unmerged (interrupted)".to_owned(),
        RunStatus::Done | RunStatus::Failed => "kept for recovery pending confirmation".to_owned(),
        other => format!("run status is {}", status_slug(other)),
    }
}

fn release_base(
    ctx: &CleanupContext<'_>,
    run: &RunCleanupInfo,
    target: Option<&Landing>,
    reason: &str,
    report: &mut BranchCleanupReport,
) {
    let mirror = Path::new(&run.mirror_remote);
    let rule = &mirror_ref_rules(&run.id)[1];
    let checked = checked_out_branches(ctx.git, mirror);
    let proof = check_base_release(ctx.store, ctx.git, ctx.repo_cwd, mirror, run, &run.base_sha)
        .and_then(|()| target.map_or(Ok(()), |t| t.check(ctx.git, ctx.repo_cwd)))
        .and(checked);
    match proof {
        Ok(checked) => {
            let expected = BTreeMap::from([(rule.prefix.clone(), run.base_sha.clone())]);
            delete_matching_mirror_refs(
                ctx.git,
                mirror,
                &checked,
                &run.id,
                rule,
                reason,
                report,
                Some(&expected),
            );
        }
        Err(detail) => keep_matching_mirror_refs(ctx.git, mirror, &run.id, rule, &detail, report),
    }
}

fn local_mirror_preflight(
    git: &Path,
    repo: &Path,
    mirror: &Path,
    run: &RunCleanupInfo,
    target: &Landing,
) -> std::result::Result<(), String> {
    target.check(git, repo)?;
    if let Some(result) = run.result_sha.as_deref() {
        if cherry_status(git, repo, &target.sha, result)? == CherryStatus::HasPlus {
            return Err(format!("unmerged ({})", status_slug(run.status)));
        }
    }
    if !mirror.is_dir() {
        return Ok(());
    }
    let prefix = format!("refs/heads/agent/{}/", run.id);
    let refs = list_refs_with_tips(git, mirror, &prefix)?;
    for (name, tip) in refs {
        if !exact_mirror_attempt_ref(&name, &run.id) {
            continue;
        }
        match mirror_cherry_status(git, repo, mirror, &target.sha, &tip)? {
            CherryStatus::AllMinus | CherryStatus::Empty => {}
            CherryStatus::HasPlus => return Err(format!("unmerged ({})", status_slug(run.status))),
        }
    }
    Ok(())
}

fn cleanup_local_mirror_refs(
    ctx: &CleanupContext<'_>,
    mirror: &Path,
    run: &RunCleanupInfo,
    target: &Landing,
    report: &mut BranchCleanupReport,
) {
    let git = ctx.git;
    let repo = ctx.repo_cwd;
    if !mirror.is_dir() {
        return;
    }
    // Repeating this preflight is intentional and safe.
    if let Err(reason) = local_mirror_preflight(git, repo, mirror, run, target) {
        if !reason.starts_with("unmerged (") {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "mirror".into(),
                run_id: Some(run.id.clone()),
                ref_name: None,
                detail: reason.clone(),
            });
        }
        keep_mirror_refs(git, mirror, &run.id, &reason, report);
        return;
    }

    let checked = match checked_out_branches(git, mirror) {
        Ok(value) => value,
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "mirror".into(),
                run_id: Some(run.id.clone()),
                ref_name: None,
                detail,
            });
            return;
        }
    };
    let prefix = format!("refs/heads/agent/{}/", run.id);
    let refs = match list_refs_with_tips(git, mirror, &prefix) {
        Ok(value) => value,
        Err(detail) => {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "mirror".into(),
                run_id: Some(run.id.clone()),
                ref_name: Some(prefix),
                detail,
            });
            return;
        }
    };
    for (name, tip) in refs {
        if !exact_mirror_attempt_ref(&name, &run.id) {
            continue;
        }
        let status = mirror_cherry_status(git, repo, mirror, &target.sha, &tip);
        let reason = match status {
            Ok(CherryStatus::Empty | CherryStatus::AllMinus) if !checked.contains(&name) => {
                match target
                    .check(git, repo)
                    .and_then(|()| safe_delete_ref(git, mirror, &name, &tip, &checked))
                {
                    Ok(()) => {
                        report.deleted.push(DeletedRefEntry {
                            repo_kind: "mirror".into(),
                            run_id: Some(run.id.clone()),
                            ref_name: name,
                            old_sha: tip,
                            reason: target.reason(run),
                        });
                        continue;
                    }
                    Err(detail) => detail,
                }
            }
            Ok(CherryStatus::Empty | CherryStatus::AllMinus) => {
                "checked out in a worktree".to_owned()
            }
            Ok(CherryStatus::HasPlus) => format!("unmerged ({})", status_slug(run.status)),
            Err(detail) => detail,
        };
        report.kept.push(KeptRefEntry {
            repo_kind: "mirror".into(),
            run_id: Some(run.id.clone()),
            ref_name: name,
            tip_sha: Some(tip),
            reason,
        });
    }
    release_base(ctx, run, Some(target), &target.reason(run), report);
}

fn keep_matching_mirror_refs(
    git: &Path,
    mirror: &Path,
    run_id: &str,
    rule: &MirrorRefRule<'_>,
    reason: &str,
    report: &mut BranchCleanupReport,
) {
    if let Ok(refs) = list_refs_with_tips(git, mirror, &rule.prefix) {
        for (ref_name, tip_sha) in refs {
            if (rule.matches_exact)(&ref_name, run_id) {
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

fn keep_mirror_refs(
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
    for rule in &mirror_ref_rules(run_id) {
        keep_matching_mirror_refs(git, &mirror, run_id, rule, reason, report);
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
/// plus `refs/bases/<runId>` in the mirror for every Run whose commits a
/// confirmed merge contains.
///
/// Failures are logged and recorded in the store and returned report; this
/// function never fails the merge.
pub fn cleanup_after_confirmed_merge(store: &Store, gate: &PrGateDto) -> BranchCleanupReport {
    cleanup_after_merge_observation(store, gate, None)
}

pub(crate) fn keep_after_unconfirmed_github_merge(
    store: &Store,
    gate: &PrGateDto,
    reason: &str,
) -> BranchCleanupReport {
    if gate.kind != PrGateKind::PerRun {
        return BranchCleanupReport::default();
    }
    cleanup_after_merge_observation(store, gate, Some(reason))
}

pub(crate) async fn record_unconfirmed_github_merge(
    store: &Store,
    gate: &PrGateDto,
    reason: String,
) {
    if gate.kind != PrGateKind::PerRun {
        return;
    }
    let store = store.clone();
    let gate = gate.clone();
    if let Err(err) = tokio::task::spawn_blocking(move || {
        match store.merge_branch_cleanup_report(&gate.id) {
            Ok(Some(report))
                if report.get("unconfirmed_reason").and_then(|v| v.as_str())
                    == Some(reason.as_str()) =>
            {
                return
            }
            Err(err) => eprintln!("branch cleanup report lookup failed for {}: {err}", gate.id),
            _ => {}
        }
        keep_after_unconfirmed_github_merge(&store, &gate, &reason);
    })
    .await
    {
        eprintln!("branch cleanup task failed: {err}");
    }
}

const MERGER_HOLD: &str = "kept: designated merger verification required";

fn cleanup_after_merge_observation(
    store: &Store,
    gate: &PrGateDto,
    keep_reason: Option<&str>,
) -> BranchCleanupReport {
    let mut report = BranchCleanupReport {
        unconfirmed_reason: keep_reason.map(str::to_owned),
        ..BranchCleanupReport::default()
    };
    if keep_reason.is_none() && gate.status != PrGateStatus::Merged {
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
    // Serialize with local publishers, including ones using linked worktrees.
    // A moved target while we waited invalidates the previous delivery check.
    let lock = MirrorManager::reference_lock(&repo_cwd);
    let guard = lock.as_ref().ok().and_then(|lock| lock.lock().ok());
    let mut local_job = false;
    let intact = match store.gate_settlement(&gate.id) {
        Ok(Some(row)) => match row.delivery {
            polyclave_store::Delivery::LocalJob { job, target, .. } => {
                local_job = true;
                let cleaning = row.next == polyclave_store::SettlementStep::Cleanup;
                let tip = |name: &str| MirrorManager::branch_tip_oid(&repo_cwd, name);
                matches!(tip(&target), Ok(Some(tip)) if tip == gate.head_sha)
                    && match tip(&job) {
                        Ok(Some(tip)) => tip == gate.head_sha,
                        // An earlier pass deleted it and stopped before its receipt.
                        Ok(None) => cleaning && job != target,
                        Err(_) => false,
                    }
            }
            polyclave_store::Delivery::LocalResult { .. } => false,
            polyclave_store::Delivery::Hosted { .. } => true,
        },
        Ok(None) => true,
        Err(_) => false,
    };
    if guard.is_none() || !intact {
        report.errors.push(CleanupErrorEntry {
            repo_kind: "project".into(),
            run_id: Some(gate.run_id.clone()),
            ref_name: None,
            detail: "could not confirm repository lock or local delivery refs".into(),
        });
        record_merge_report(store, &gate.id, &repo_str, &report);
        return report;
    }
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

    let reason = if gate.kind == PrGateKind::PerRun {
        format!(
            "merged on GitHub (PR #{})",
            gate.pr_number.unwrap_or_default()
        )
    } else {
        format!("merged in gate {}", gate.id)
    };
    let ctx = CleanupContext {
        store,
        git: &git,
        repo_cwd: &repo_cwd,
        reason: &reason,
        project_checked_out: &project_checked_out,
        project_polyclave_refs: &project_polyclave_refs,
    };
    if !owns_repository(&primary_run, &repo_cwd) {
        keep_single_run(
            &ctx,
            &primary_run,
            "repository ownership unconfirmed",
            &mut report,
        );
        record_merge_report(store, &gate.id, &repo_str, &report);
        return report;
    }
    match gate.kind {
        PrGateKind::PerRun => {
            if let Some(reason) = keep_reason {
                keep_single_run(&ctx, &primary_run, reason, &mut report);
            } else if primary_run.merger_verification_pending {
                keep_single_run(&ctx, &primary_run, MERGER_HOLD, &mut report);
            } else if gate.pr_number.is_none() {
                keep_single_run(&ctx, &primary_run, "kept: PR number missing", &mut report);
            } else {
                cleanup_single_merged_run(&ctx, &primary_run, &gate.head_sha, &mut report);
            }
        }
        PrGateKind::JobBranch => {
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
            let target = store
                .pr_gate(&gate.id)
                .ok()
                .filter(|saved| saved == gate)
                .and_then(|saved| {
                    Landing::for_hosted_job(store, &git, &repo_cwd, &saved)
                        .or_else(|| Landing::for_job(&git, &repo_cwd, &saved))
                });
            for run in &ticket_runs {
                if !owns_repository(run, &repo_cwd) {
                    continue;
                }
                if run.merger_verification_pending {
                    keep_single_run(&ctx, run, MERGER_HOLD, &mut report);
                    continue;
                }
                if let Some(target) = &target {
                    cleanup_ticket_run_after_job_merge(&ctx, run, target, &mut report);
                } else {
                    keep_single_run(
                        &ctx,
                        run,
                        &format!("unmerged ({})", status_slug(run.status)),
                        &mut report,
                    );
                }
            }
            // A merged status without a journal proves the Runs, not that this
            // host may delete the job branch.
            if let Some(target) = target
                .as_ref()
                .filter(|t| local_job || matches!(t.proof, LandingProof::HostedPr(_)))
            {
                let hold = primary_run.merger_verification_pending;
                delete_merged_job_branch(&ctx, gate, target, hold, &mut report);
            }
        }
    }

    report.flag_unproven_results(store, &repo_cwd);
    record_merge_report(store, &gate.id, &repo_str, &report);
    report
}

/// Deletes the local `lead/<job>` of a hosted or verified local merge while it
/// still points at the merged head. After a local merge the same transaction
/// verifies the base branch. A branch on GitHub is never touched.
fn delete_merged_job_branch(
    ctx: &CleanupContext<'_>,
    gate: &PrGateDto,
    target: &Landing,
    hold: bool,
    report: &mut BranchCleanupReport,
) {
    let job = gate.job_branch.as_deref().unwrap_or(&gate.branch);
    if !job.starts_with("lead/") || gate.base_branch.as_deref() == Some(job) {
        return;
    }
    let ref_name = format!("refs/heads/{job}");
    let error = |detail| CleanupErrorEntry {
        repo_kind: "project".to_owned(),
        run_id: None,
        ref_name: Some(ref_name.clone()),
        detail,
    };
    let tip = match list_refs_with_tips(ctx.git, ctx.repo_cwd, &ref_name) {
        Ok(mut refs) => match refs.remove(&ref_name) {
            Some(tip) => tip,
            None => return,
        },
        Err(detail) => {
            report.errors.push(error(detail));
            return;
        }
    };
    let reason = if hold {
        MERGER_HOLD
    } else if tip != gate.head_sha {
        "kept: job branch no longer points at the merged head"
    } else if ctx.project_checked_out.contains(&ref_name) {
        "checked out in a worktree"
    } else {
        let deleted = check_deletable_ref(
            ctx.git,
            ctx.repo_cwd,
            &ref_name,
            &tip,
            ctx.project_checked_out,
        )
        .and_then(|()| target.delete_verified(ctx.git, ctx.repo_cwd, &ref_name, &tip));
        match deleted {
            Ok(()) => {
                report.deleted.push(DeletedRefEntry {
                    repo_kind: "project".to_owned(),
                    run_id: None,
                    ref_name,
                    old_sha: tip,
                    reason: match &target.proof {
                        LandingProof::HostedPr(pr) => format!("merged on GitHub (PR #{pr})"),
                        LandingProof::Branch(base) => {
                            format!("merged into {base} at {}", target.sha)
                        }
                    },
                });
                return;
            }
            Err(detail) => {
                report.errors.push(error(detail));
                "delete failed"
            }
        }
    };
    report.kept.push(KeptRefEntry {
        repo_kind: "project".to_owned(),
        run_id: None,
        ref_name,
        tip_sha: Some(tip),
        reason: reason.to_owned(),
    });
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
    store: &'a Store,
    git: &'a Path,
    repo_cwd: &'a Path,
    reason: &'a str,
    project_checked_out: &'a HashSet<String>,
    project_polyclave_refs: &'a BTreeMap<String, String>,
}

fn owns_repository(run: &RunCleanupInfo, repo: &Path) -> bool {
    let mirror = Path::new(&run.mirror_remote);
    canonical_real_path(Path::new(&run.repo_cwd)).is_ok_and(|path| path == repo)
        && (mirror.as_os_str().is_empty()
            || canonical_real_path(mirror).is_ok_and(|path| path == mirror))
}

fn keep_single_run(
    ctx: &CleanupContext<'_>,
    run: &RunCleanupInfo,
    reason: &str,
    report: &mut BranchCleanupReport,
) {
    if !is_valid_run_id(&run.id) {
        return;
    }
    let poly_ref = format!("refs/heads/polyclave/{}", run.id);
    if let Some(tip) = ctx.project_polyclave_refs.get(&poly_ref) {
        report.kept.push(KeptRefEntry {
            repo_kind: "project".to_owned(),
            run_id: Some(run.id.clone()),
            ref_name: poly_ref,
            tip_sha: Some(tip.clone()),
            reason: reason.to_owned(),
        });
    }
    keep_mirror_refs(
        ctx.git,
        Path::new(&run.mirror_remote),
        &run.id,
        reason,
        report,
    );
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
    if run.result_sha.as_deref() != Some(gate_head_sha) {
        let reason = format!(
            "kept: PR head {} != run result {}",
            gate_head_sha,
            run.result_sha.as_deref().unwrap_or("missing")
        );
        keep_single_run(ctx, run, &reason, report);
        return;
    }
    if recovery_dependency(ctx.store, run) {
        let poly_ref = format!("refs/heads/polyclave/{}", run.id);
        let keep_reason = keep_status(run);
        if let Some(tip) = ctx.project_polyclave_refs.get(&poly_ref) {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run.id.clone()),
                ref_name: poly_ref,
                tip_sha: Some(tip.clone()),
                reason: keep_reason.clone(),
            });
        }
        keep_mirror_refs(
            ctx.git,
            Path::new(&run.mirror_remote),
            &run.id,
            &keep_reason,
            report,
        );
        return;
    }
    let mirror = Path::new(&run.mirror_remote);
    let mut verified_tips = BTreeMap::new();
    if mirror.is_dir() {
        let prefix = format!("refs/heads/agent/{}/", run.id);
        match list_refs_with_tips(ctx.git, mirror, &prefix) {
            Ok(refs) => {
                if refs.iter().any(|(name, tip)| {
                    exact_mirror_attempt_ref(name, &run.id)
                        && tip != gate_head_sha
                        && !is_ancestor(ctx.git, mirror, tip, gate_head_sha)
                        && !is_ancestor(ctx.git, ctx.repo_cwd, tip, gate_head_sha)
                }) {
                    keep_single_run(
                        ctx,
                        run,
                        "kept: agent ref is not contained in merged head",
                        report,
                    );
                    return;
                }
                verified_tips = refs;
            }
            Err(detail) => {
                report.errors.push(CleanupErrorEntry {
                    repo_kind: "mirror".into(),
                    run_id: Some(run.id.clone()),
                    ref_name: Some(prefix),
                    detail,
                });
                keep_single_run(ctx, run, "kept: agent refs could not be checked", report);
                return;
            }
        }
    }
    let poly_ref = format!("refs/heads/polyclave/{}", run.id);
    let mut keep_mirror_reason: Option<&'static str> =
        if ctx.project_checked_out.contains(&poly_ref) {
            Some("checked out in a worktree")
        } else {
            None
        };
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
                    Ok(()) => {
                        report.deleted.push(DeletedRefEntry {
                            repo_kind: "project".to_owned(),
                            run_id: Some(run.id.clone()),
                            ref_name: poly_ref,
                            old_sha: tip_sha.clone(),
                            reason: ctx.reason.to_owned(),
                        });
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
        keep_mirror_refs(ctx.git, mirror, &run.id, keep_reason, report);
    } else {
        delete_mirror_refs(ctx, run, report, &verified_tips);
    }
}

fn cleanup_ticket_run_after_job_merge(
    ctx: &CleanupContext<'_>,
    run: &RunCleanupInfo,
    target: &Landing,
    report: &mut BranchCleanupReport,
) {
    if !is_valid_run_id(&run.id) {
        return;
    }
    let poly_ref = format!("refs/heads/polyclave/{}", run.id);
    let mirror = Path::new(&run.mirror_remote);
    let unmerged = format!("unmerged ({})", status_slug(run.status));
    let merged_reason = target.reason(run);
    let local_ctx = CleanupContext {
        reason: &merged_reason,
        ..*ctx
    };
    if recovery_dependency(ctx.store, run) {
        let keep_reason = keep_status(run);
        if let Some(tip) = ctx.project_polyclave_refs.get(&poly_ref) {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run.id.clone()),
                ref_name: poly_ref,
                tip_sha: Some(tip.clone()),
                reason: keep_reason.clone(),
            });
        }
        keep_mirror_refs(ctx.git, mirror, &run.id, &keep_reason, report);
        return;
    }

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
            keep_mirror_refs(ctx.git, mirror, &run.id, keep_reason, report);
            return;
        }
        if let Err(reason) = local_mirror_preflight(ctx.git, ctx.repo_cwd, mirror, run, target) {
            if !reason.starts_with("unmerged (") {
                report.errors.push(CleanupErrorEntry {
                    repo_kind: "project".into(),
                    run_id: Some(run.id.clone()),
                    ref_name: Some(poly_ref.clone()),
                    detail: reason.clone(),
                });
            }
            report.kept.push(KeptRefEntry {
                repo_kind: "project".into(),
                run_id: Some(run.id.clone()),
                ref_name: poly_ref,
                tip_sha: Some(tip_sha.clone()),
                reason: reason.clone(),
            });
            keep_mirror_refs(ctx.git, mirror, &run.id, &reason, report);
            return;
        }
        match cherry_status(ctx.git, ctx.repo_cwd, &target.sha, tip_sha) {
            Ok(CherryStatus::AllMinus | CherryStatus::Empty) => {
                // The preflight checked result_sha separately: a stale branch
                // at an already-landed commit does not prove the result landed.
                delete_project_and_mirror(
                    &local_ctx, mirror, run, &poly_ref, tip_sha, target, report,
                );
            }
            Ok(CherryStatus::HasPlus) => {
                report.kept.push(KeptRefEntry {
                    repo_kind: "project".to_owned(),
                    run_id: Some(run.id.clone()),
                    ref_name: poly_ref,
                    tip_sha: Some(tip_sha.clone()),
                    reason: unmerged.clone(),
                });
                keep_mirror_refs(ctx.git, mirror, &run.id, &unmerged, report);
            }
            Err(detail) => {
                let reason = format!("git cherry failed: {detail}");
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
                    reason: reason.clone(),
                });
                keep_mirror_refs(ctx.git, mirror, &run.id, &reason, report);
            }
        }
    } else if ctx.project_checked_out.contains(&poly_ref) {
        keep_mirror_refs(
            ctx.git,
            mirror,
            &run.id,
            "checked out in a worktree",
            report,
        );
    } else {
        cleanup_local_mirror_refs(ctx, mirror, run, target, report);
    }
}

fn delete_project_and_mirror(
    ctx: &CleanupContext<'_>,
    mirror: &Path,
    run: &RunCleanupInfo,
    poly_ref: &str,
    tip_sha: &str,
    target: &Landing,
    report: &mut BranchCleanupReport,
) {
    let run_id = &run.id;
    if let Err(reason) = local_mirror_preflight(ctx.git, ctx.repo_cwd, mirror, run, target) {
        if !reason.starts_with("unmerged (") {
            report.errors.push(CleanupErrorEntry {
                repo_kind: "project".into(),
                run_id: Some(run_id.clone()),
                ref_name: Some(poly_ref.into()),
                detail: reason.clone(),
            });
        }
        report.kept.push(KeptRefEntry {
            repo_kind: "project".into(),
            run_id: Some(run_id.clone()),
            ref_name: poly_ref.into(),
            tip_sha: Some(tip_sha.into()),
            reason: reason.clone(),
        });
        keep_mirror_refs(ctx.git, mirror, run_id, &reason, report);
        return;
    }
    match target.delete_project(ctx.git, ctx.repo_cwd, poly_ref, tip_sha) {
        Ok(()) => {
            report.deleted.push(DeletedRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: poly_ref.to_owned(),
                old_sha: tip_sha.to_owned(),
                reason: ctx.reason.to_owned(),
            });
            cleanup_local_mirror_refs(ctx, mirror, run, target, report);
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
            keep_mirror_refs(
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
/// yet been recorded in the store, or backfills `refs/bases/<runId>` pruning once
/// if C1's one-time cleanup already ran before C2. Returns `None` when already
/// completely done or when the repository cannot be inspected.
pub fn run_one_time_cleanup_for_project(
    store: &Store,
    repo_cwd: &Path,
) -> Option<BranchCleanupReport> {
    let repo_real = canonical_real_path(repo_cwd).unwrap_or_else(|_| repo_cwd.to_path_buf());
    let repo_str = repo_real.to_string_lossy().into_owned();
    let lock = MirrorManager::reference_lock(&repo_real).ok()?;
    let _guard = lock.lock().ok()?;
    let existing_report = match store.project_branch_cleanup_report(&repo_str) {
        Ok(Some(record)) => match serde_json::from_value::<BranchCleanupReport>(record.report) {
            Ok(report) if report.mirror_bases_pruned => return None,
            Ok(report) => Some(report),
            Err(err) => {
                eprintln!("one-time branch cleanup report parse failed for {repo_str}: {err}");
                return None;
            }
        },
        Ok(None) => None,
        Err(err) => {
            eprintln!("one-time branch cleanup check failed for {repo_str}: {err}");
            return None;
        }
    };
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
    let runs_map: HashMap<String, RunCleanupInfo> = runs_list
        .into_iter()
        .filter(|run| owns_repository(run, &repo_real))
        .map(|r| (r.id.clone(), r))
        .collect();

    if let Some(mut existing) = existing_report {
        // C1 already ran for this project: do NOT re-run polyclave/* cleanup.
        // Prune only refs/bases/<runId> whose polyclave/<runId> and agent/<runId>/a<n>
        // are absent and whose recorded project deletion can still be proven.
        let mut backfill = BranchCleanupReport {
            mirror_bases_pruned: true,
            ..BranchCleanupReport::default()
        };
        prune_absent_run_mirror_bases(
            store,
            &git,
            &repo_real,
            &checked_out,
            &polyclave_refs,
            &runs_map,
            Some(&existing),
            &mut backfill,
        );
        backfill.flag_unproven_results(store, &repo_real);
        existing.deleted.extend(backfill.deleted.iter().cloned());
        existing.kept.extend(backfill.kept.iter().cloned());
        existing.errors.extend(backfill.errors.iter().cloned());
        existing.flag_unproven_results(store, &repo_real);
        existing.mirror_bases_pruned = true;
        log_report(&format!("one-time refs/bases {repo_str}"), &backfill);
        if !backfill.errors.is_empty() && backfill.deleted.is_empty() {
            return Some(backfill);
        }
        return match serde_json::to_value(&existing) {
            Ok(value) => match store.record_project_mirror_bases_cleanup(&repo_str, &value) {
                Ok(true) => Some(backfill),
                Ok(false) => None,
                Err(err) => {
                    eprintln!(
                        "one-time refs/bases cleanup failed to record report for {repo_str}: {err}"
                    );
                    Some(backfill)
                }
            },
            Err(err) => {
                eprintln!("one-time refs/bases cleanup failed to serialize report: {err}");
                Some(backfill)
            }
        };
    }

    let ctx = CleanupContext {
        store,
        git: &git,
        repo_cwd: &repo_real,
        reason: "",
        project_checked_out: &checked_out,
        project_polyclave_refs: &polyclave_refs,
    };
    let mut report = BranchCleanupReport {
        mirror_bases_pruned: true,
        ..BranchCleanupReport::default()
    };
    for (ref_name, tip_sha) in &polyclave_refs {
        let Some(run_id) = exact_polyclave_run_id(ref_name) else {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: None,
                ref_name: ref_name.clone(),
                tip_sha: Some(tip_sha.clone()),
                reason: "does not match refs/heads/polyclave/<runId>".to_owned(),
            });
            continue;
        };
        // The globally unique ID is not ownership proof for this repository.
        let Some(run) = runs_map.get(run_id).cloned() else {
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: ref_name.clone(),
                tip_sha: Some(tip_sha.clone()),
                reason: "unknown run id".to_owned(),
            });
            continue;
        };
        if run.merger_verification_pending || checked_out.contains(ref_name) {
            let reason = if run.merger_verification_pending {
                MERGER_HOLD
            } else {
                "checked out in a worktree"
            };
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: ref_name.clone(),
                tip_sha: Some(tip_sha.clone()),
                reason: reason.to_owned(),
            });
            keep_mirror_refs(
                &git,
                Path::new(&run.mirror_remote),
                &run.id,
                reason,
                &mut report,
            );
            continue;
        }
        if recovery_dependency(store, &run) {
            let reason = keep_status(&run);
            report.kept.push(KeptRefEntry {
                repo_kind: "project".to_owned(),
                run_id: Some(run_id.to_owned()),
                ref_name: ref_name.clone(),
                tip_sha: Some(tip_sha.clone()),
                reason: reason.clone(),
            });
            keep_mirror_refs(
                &git,
                Path::new(&run.mirror_remote),
                &run.id,
                &reason,
                &mut report,
            );
            continue;
        }
        if let Some(target) = Landing::for_startup(store, &git, &repo_real, &run) {
            cleanup_ticket_run_after_job_merge(&ctx, &run, &target, &mut report);
        } else {
            keep_single_run(&ctx, &run, "delivery target unconfirmed", &mut report);
        }
    }

    for run in runs_map.values() {
        let poly_ref = format!("refs/heads/polyclave/{}", run.id);
        if !polyclave_refs.contains_key(&poly_ref) && !checked_out.contains(&poly_ref) {
            if recovery_dependency(store, run) {
                keep_single_run(&ctx, run, &keep_status(run), &mut report);
                continue;
            }
            if let Some(target) = Landing::for_startup(store, &git, &repo_real, run) {
                cleanup_local_mirror_refs(
                    &ctx,
                    Path::new(&run.mirror_remote),
                    run,
                    &target,
                    &mut report,
                );
            } else {
                keep_single_run(&ctx, run, "delivery target unconfirmed", &mut report);
            }
        }
    }

    prune_absent_run_mirror_bases(
        store,
        &git,
        &repo_real,
        &checked_out,
        &polyclave_refs,
        &runs_map,
        None,
        &mut report,
    );

    report.flag_unproven_results(store, &repo_real);
    log_report(&format!("one-time {repo_str}"), &report);
    if !report.errors.is_empty() && report.deleted.is_empty() {
        return Some(report);
    }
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

#[allow(clippy::too_many_arguments)]
fn prune_absent_run_mirror_bases(
    store: &Store,
    git: &Path,
    repo_real: &Path,
    project_checked_out: &HashSet<String>,
    polyclave_refs: &BTreeMap<String, String>,
    runs_map: &HashMap<String, RunCleanupInfo>,
    backfill: Option<&BranchCleanupReport>,
    report: &mut BranchCleanupReport,
) {
    let mut mirrors = Vec::new();
    let mut seen_mirrors = HashSet::new();
    for run in runs_map.values() {
        let raw = Path::new(&run.mirror_remote);
        if raw.as_os_str().is_empty() || !raw.is_dir() {
            continue;
        }
        let canon = canonical_real_path(raw).unwrap_or_else(|_| raw.to_path_buf());
        if seen_mirrors.insert(canon.clone()) {
            mirrors.push(canon);
        }
    }
    mirrors.sort();

    for mirror in mirrors {
        let mirror_checked_out = match checked_out_branches(git, &mirror) {
            Ok(set) => set,
            Err(detail) => {
                report.errors.push(CleanupErrorEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: None,
                    ref_name: None,
                    detail,
                });
                continue;
            }
        };
        let mirror_agent_refs = match list_refs_with_tips(git, &mirror, "refs/heads/agent/") {
            Ok(refs) => refs,
            Err(detail) => {
                report.errors.push(CleanupErrorEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: None,
                    ref_name: Some("refs/heads/agent/".to_owned()),
                    detail,
                });
                continue;
            }
        };
        let mirror_base_refs = match list_refs_with_tips(git, &mirror, "refs/bases/") {
            Ok(refs) => refs,
            Err(detail) => {
                report.errors.push(CleanupErrorEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: None,
                    ref_name: Some("refs/bases/".to_owned()),
                    detail,
                });
                continue;
            }
        };

        for (base_ref, tip_sha) in mirror_base_refs {
            let Some(run_id) = exact_mirror_base_run_id(&base_ref) else {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: None,
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason: "does not match refs/bases/<runId>".to_owned(),
                });
                continue;
            };
            let poly_ref = format!("refs/heads/polyclave/{run_id}");
            if backfill.is_none() && polyclave_refs.contains_key(&poly_ref) {
                // Already handled by the polyclave_refs loop in a fresh one-time run.
                continue;
            }
            let Some(run) = runs_map.get(run_id) else {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".into(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason: "unknown run id".to_owned(),
                });
                continue;
            };
            if Path::new(&run.mirror_remote) != mirror {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".into(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason: "mirror ownership unconfirmed".to_owned(),
                });
                continue;
            }
            if run.merger_verification_pending
                || project_checked_out.contains(&poly_ref)
                || mirror_checked_out.contains(&base_ref)
            {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason: if run.merger_verification_pending {
                        MERGER_HOLD
                    } else {
                        "checked out in a worktree"
                    }
                    .to_owned(),
                });
                continue;
            }
            if recovery_dependency(store, run) {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason: keep_status(run),
                });
                continue;
            }
            if polyclave_refs.contains_key(&poly_ref) {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason: "polyclave branch still exists".to_owned(),
                });
                continue;
            }
            if mirror_agent_refs
                .keys()
                .any(|r| exact_mirror_attempt_ref(r, run_id))
            {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason: "mirror attempt refs still exist".to_owned(),
                });
                continue;
            }
            let proof = (|| {
                let target = Landing::for_startup(store, git, repo_real, run)
                    .ok_or_else(|| "delivery target unconfirmed".to_owned())?;
                if let Some(old) = backfill {
                    // Legacy absence alone is not proof. Require the matching
                    // project deletion AND re-prove its exact result today.
                    if !old.deleted.iter().any(|d| {
                        d.repo_kind == "project"
                            && d.run_id.as_deref() == Some(run_id)
                            && d.ref_name == poly_ref
                            && Some(d.old_sha.as_str()) == run.result_sha.as_deref()
                    }) {
                        return Err("legacy delivery evidence missing".to_owned());
                    }
                }
                local_mirror_preflight(git, repo_real, &mirror, run, &target)?;
                check_base_release(store, git, repo_real, &mirror, run, &tip_sha)?;
                target.check(git, repo_real)
            })();
            if let Err(reason) = proof {
                report.kept.push(KeptRefEntry {
                    repo_kind: "mirror".into(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    tip_sha: Some(tip_sha),
                    reason,
                });
                continue;
            }
            match safe_delete_ref(git, &mirror, &base_ref, &tip_sha, &mirror_checked_out) {
                Ok(()) => report.deleted.push(DeletedRefEntry {
                    repo_kind: "mirror".to_owned(),
                    run_id: Some(run_id.to_owned()),
                    ref_name: base_ref,
                    old_sha: tip_sha,
                    reason: "run has no project branch or mirror attempt refs".to_owned(),
                }),
                Err(detail) => {
                    report.errors.push(CleanupErrorEntry {
                        repo_kind: "mirror".to_owned(),
                        run_id: Some(run_id.to_owned()),
                        ref_name: Some(base_ref.clone()),
                        detail,
                    });
                    report.kept.push(KeptRefEntry {
                        repo_kind: "mirror".to_owned(),
                        run_id: Some(run_id.to_owned()),
                        ref_name: base_ref,
                        tip_sha: Some(tip_sha),
                        reason: "delete failed".to_owned(),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_only_cleanup_retries_and_clean_project_is_recorded_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, _, base) = init_scratch_repo(&root, "retry-project");
        let bad_mirror = root.join("not-a-repository");
        std::fs::create_dir(&bad_mirror).unwrap();
        std::fs::write(bad_mirror.join(".git"), "gitdir: missing\n").unwrap();
        let store = Store::open(root.join("retry.sqlite")).unwrap();
        seed_run(
            &store,
            "retry-ticket",
            "retry-run",
            &repo,
            &bad_mirror,
            &base,
            None,
            "failed",
        );
        for _ in 0..2 {
            let report = run_one_time_cleanup_for_project(&store, &repo).unwrap();
            assert!(!report.errors.is_empty());
            assert!(report.deleted.is_empty());
            assert!(store
                .project_branch_cleanup_report(repo.to_str().unwrap())
                .unwrap()
                .is_none());
        }
        let (clean, _, _) = init_scratch_repo(&root, "clean-project");
        assert!(run_one_time_cleanup_for_project(&store, &clean).is_some());
        assert!(store
            .project_branch_cleanup_report(clean.to_str().unwrap())
            .unwrap()
            .is_some());
        assert!(run_one_time_cleanup_for_project(&store, &clean).is_none());
    }

    #[tokio::test]
    async fn unchanged_unconfirmed_reason_preserves_report_and_changed_reason_updates_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "observer-project");
        let run = "observer-run";
        git(&repo, &["branch", &format!("polyclave/{run}"), &base]);
        let store = Store::open(root.join("observer.sqlite")).unwrap();
        seed_run(
            &store,
            "observer-ticket",
            run,
            &repo,
            &mirror,
            &base,
            None,
            "done",
        );
        let gate = store
            .create_pr_gate_with_policy(
                polyclave_store::NewPrGate {
                    run_id: run.into(),
                    repo_slug: "org/repo".into(),
                    branch: format!("polyclave/{run}"),
                    base_sha: base.clone(),
                    head_sha: base.clone(),
                    touched_paths: vec![],
                },
                None,
                Some(ScmPolicy::DesignatedMerger),
                Some("merger".into()),
            )
            .unwrap();
        store
            .record_pr_opened(&gate.id, 7, "https://example.invalid/pr/7")
            .unwrap();
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingMerger)
            .unwrap();
        let observer = ScmObserver::new(
            store.clone(),
            Arc::new(FakeMergeScm {
                base_sha: base.clone(),
                head_sha: base.clone(),
                merged: AtomicBool::new(false),
                merge_calls: Mutex::new(Vec::new()),
            }),
        );
        observer.poll_once().await.unwrap();
        let mut row = store.list_merge_branch_cleanups().unwrap().pop().unwrap();
        row.report["sentinel"] = serde_json::json!(true);
        store
            .record_merge_branch_cleanup(&gate.id, &row.repo_cwd, &row.report)
            .unwrap();
        let before = git_spawn_counts().lock().unwrap().clone();
        observer.poll_once().await.unwrap();
        let after = git_spawn_counts().lock().unwrap().clone();
        for path in [&repo, &mirror] {
            assert_eq!(after.get(path), before.get(path));
        }
        assert_eq!(
            store.list_merge_branch_cleanups().unwrap()[0].report,
            row.report
        );
        let changed_observer = ScmObserver::new(
            store.clone(),
            Arc::new(FakeMergeScm {
                base_sha: base.clone(),
                head_sha: "different-head".into(),
                merged: AtomicBool::new(true),
                merge_calls: Mutex::new(Vec::new()),
            }),
        );
        changed_observer.poll_once().await.unwrap();
        let changed = store.list_merge_branch_cleanups().unwrap().pop().unwrap();
        assert_ne!(changed.report, row.report);
        assert!(changed.report["kept"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["reason"].as_str().unwrap().starts_with("kept: PR head ")));
    }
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
        base_sha: String,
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
                    base: Some(crate::scm::PrBase {
                        repo_slug: _repo_slug.into(),
                        branch: "main".into(),
                        sha: self.base_sha.clone(),
                    }),
                    merge_commit_sha: Some("f".repeat(40)),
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
        fn candidate_ci<'a>(
            &'a self,
            _repo_slug: &'a str,
            _base_branch: &'a str,
            _head_sha: &'a str,
        ) -> BoxFuture<'a, Result<crate::scm::CandidateCi, ScmError>> {
            Box::pin(async {
                Ok(crate::scm::CandidateCi {
                    required: vec![],
                    checks: vec![crate::scm::CheckRunInfo {
                        source: crate::scm::CheckSource::Run { app_id: None },
                        id: 1,
                        name: "ci".into(),
                        status: "completed".into(),
                        conclusion: Some("success".into()),
                        html_url: None,
                    }],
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
        ) -> BoxFuture<'a, Result<crate::scm::MergeReceipt, ScmError>> {
            self.merge_calls.lock().unwrap().push(pr_node_id.to_owned());
            self.merged.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(crate::scm::MergeReceipt::fixture(7)) })
        }
        fn merge_single_account<'a>(
            &'a self,
            _repo_slug: &'a str,
            pr_node_id: &'a str,
            _expected_head_oid: &'a str,
        ) -> BoxFuture<'a, Result<crate::scm::MergeReceipt, ScmError>> {
            if self
                .merge_calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call == "reject")
            {
                return Box::pin(async {
                    Err(ScmError::Http {
                        op: "merge",
                        status: 405,
                        message: "rejected".into(),
                    })
                });
            }
            self.merge_calls.lock().unwrap().push(pr_node_id.to_owned());
            self.merged.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(crate::scm::MergeReceipt::fixture(7)) })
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
            base_sha: base_sha.clone(),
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
        store.record_merger_comment(&gate_b.id, &sha_b).unwrap();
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
        store.record_merger_comment(&gate_c.id, &sha_c).unwrap();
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
                        base: Some(crate::scm::PrBase {
                            repo_slug: "org/repo".into(),
                            branch: "main".into(),
                            sha: "post-merge".into(),
                        }),
                        merge_commit_sha: Some("f".repeat(40)),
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
            ) -> BoxFuture<'a, Result<crate::scm::MergeReceipt, ScmError>> {
                unreachable!()
            }
            fn merge_single_account<'a>(
                &'a self,
                _: &'a str,
                _: &'a str,
                _: &'a str,
            ) -> BoxFuture<'a, Result<crate::scm::MergeReceipt, ScmError>> {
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
        let c2_a1 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/two-wip.rs",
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
                mirror.to_str().unwrap(),
                &format!("refs/heads/agent/{r2}/a1"),
            ],
        );
        git(&work_jb, &["cherry-pick", &c2_a1]);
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
            .any(|k| k.run_id.as_deref() == Some(r3) && k.reason == "unmerged (done)"));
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
    fn one_time_cleanup_deletes_cherry_merged_runs_of_any_status_keeps_unmerged_and_runs_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base_sha) = init_scratch_repo(&root, "repo-once");

        let r_fail = "rf1111111";
        let r_int = "ri2222222";
        let r_fail_merged = "rfmerged1";
        let r_int_merged = "rimerged1";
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
        let c_fail_merged = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/fm.rs",
            "pub fn fm() {}\n",
            "fm",
            r_fail_merged,
            1,
            true,
        );
        let c_int_merged = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/im.rs",
            "pub fn im() {}\n",
            "im",
            r_int_merged,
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
        git(&repo, &["cherry-pick", &c_fail_merged]);
        git(&repo, &["cherry-pick", &c_int_merged]);
        for id in [r_int, r_int_merged] {
            git(
                &mirror,
                &["update-ref", &format!("refs/bases/{id}"), &base_sha],
            );
        }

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
            r_fail_merged,
            &repo,
            &mirror,
            &base_sha,
            None,
            "failed",
        );
        seed_run(
            &store,
            "t1",
            r_int_merged,
            &repo,
            &mirror,
            &base_sha,
            None,
            "interrupted",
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
        for id in [r_fail_merged, r_cherry, r_ff] {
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
        for id in [
            r_fail,
            r_int,
            r_int_merged,
            r_unmerged,
            r_wt,
            r_running,
            r_pending,
            r_needs_review,
        ] {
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
            .any(|k| k.run_id.as_deref() == Some(r_unmerged) && k.reason == "unmerged (done)"));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r_fail) && k.reason == "unmerged (failed)"));
        assert!(report
            .kept
            .iter()
            .any(|k| k.run_id.as_deref() == Some(r_int) && k.reason == "unmerged (interrupted)"));
        assert!(report.pending_confirmation.contains(&r_unmerged.to_owned()));
        for id in [r_running, r_pending, r_cherry, "unknown99"] {
            assert!(!report.pending_confirmation.contains(&id.to_owned()));
        }
        assert!(ref_exists(&mirror, &format!("refs/bases/{r_int}")));
        assert!(ref_exists(&mirror, &format!("refs/bases/{r_int_merged}")));
        assert!(report
            .kept
            .iter()
            .any(|k| k.ref_name == format!("refs/bases/{r_int_merged}")));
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
        assert_eq!(
            exact_mirror_base_run_id("refs/bases/r1234abcd"),
            Some("r1234abcd")
        );
        assert_eq!(exact_mirror_base_run_id("refs/bases/r1234abcd/extra"), None);
        assert_eq!(exact_mirror_base_run_id("refs/bases/"), None);
        assert_eq!(exact_mirror_base_run_id("refs/bases/-bad"), None);
        assert_eq!(exact_mirror_base_run_id("refs/heads/main"), None);
        assert!(exact_mirror_base_ref("refs/bases/r1234abcd", "r1234abcd"));
        assert!(!exact_mirror_base_ref(
            "refs/bases/r1234abcd/extra",
            "r1234abcd"
        ));
    }

    #[test]
    fn confirmed_merge_prunes_mirror_bases_for_deleted_runs_and_keeps_unmerged_and_checked_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base_sha) = init_scratch_repo(&root, "repo-c2-merge");

        // r1: merged directly; has refs/bases/r1.
        let r1 = "rc2m11111";
        let c1 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/m1.rs",
            "pub fn m1() {}\n",
            "m1",
            r1,
            1,
            true,
        );
        git(
            &mirror,
            &["update-ref", &format!("refs/bases/{r1}"), &base_sha],
        );

        // r6: merged directly, with a non-matching refs/bases/<r6>/extra (cannot share name with a file ref).
        let r6 = "rc2m66666";
        git(
            &mirror,
            &["update-ref", &format!("refs/bases/{r6}/extra"), &base_sha],
        );

        // r2: cherry-merged into job branch; has refs/bases/r2.
        let r2 = "rc2m22222";
        let c2_orig = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/m2.rs",
            "pub fn m2() {}\n",
            "m2",
            r2,
            1,
            true,
        );
        git(
            &mirror,
            &["update-ref", &format!("refs/bases/{r2}"), &base_sha],
        );

        let work_jb = root.join("work-c2-jb");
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
        git(&work_jb, &["checkout", "-B", "lead/c2", &c1]);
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
            &["push", repo.to_str().unwrap(), "HEAD:refs/heads/lead/c2"],
        );
        let _ = std::fs::remove_dir_all(&work_jb);

        // r3: unmerged done Run; refs/bases/r3 must survive and be reported.
        let r3 = "rc2m33333";
        let c3 = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/m3.rs",
            "pub fn m3() {}\n",
            "m3",
            r3,
            1,
            true,
        );
        git(
            &mirror,
            &["update-ref", &format!("refs/bases/{r3}"), &base_sha],
        );

        // r4: merged commit, but polyclave/r4 is checked out in a worktree; refs/bases/r4 must survive.
        let r4 = "rc2m44444";
        git(&repo, &["branch", &format!("polyclave/{r4}"), &c1]);
        git(&mirror, &["branch", &format!("agent/{r4}/a1"), &c1]);
        git(
            &mirror,
            &["update-ref", &format!("refs/bases/{r4}"), &base_sha],
        );
        let wt_r4 = root.join("wt-c2-r4");
        git(
            &repo,
            &[
                "worktree",
                "add",
                wt_r4.to_str().unwrap(),
                &format!("polyclave/{r4}"),
            ],
        );

        // r5: active running Run on same ticket; refs/bases/r5 must survive.
        let r5 = "rc2m55555";
        git(
            &mirror,
            &["update-ref", &format!("refs/bases/{r5}"), &base_sha],
        );

        git(&repo, &["checkout", "--detach", &job_head]);
        git(
            &repo,
            &["update-ref", "refs/heads/main", &job_head, &base_sha],
        );

        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store,
            "t-c2",
            r1,
            &repo,
            &mirror,
            &base_sha,
            Some(&c1),
            "done",
        );
        seed_run(
            &store,
            "t-c2",
            r2,
            &repo,
            &mirror,
            &base_sha,
            Some(&c2_orig),
            "done",
        );
        seed_run(
            &store,
            "t-c2",
            r3,
            &repo,
            &mirror,
            &base_sha,
            Some(&c3),
            "done",
        );
        seed_run(
            &store,
            "t-c2",
            r4,
            &repo,
            &mirror,
            &base_sha,
            Some(&c1),
            "done",
        );
        seed_run(
            &store, "t-c2", r5, &repo, &mirror, &base_sha, None, "running",
        );
        seed_run(
            &store,
            "t-c2",
            r6,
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
                    ticket_id: "t-c2".into(),
                    repo_slug: "local/repo-c2".into(),
                    job_branch: "lead/c2".into(),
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

        assert!(!ref_exists(&mirror, &format!("refs/bases/{r1}")));
        assert!(ref_exists(&mirror, &format!("refs/bases/{r6}/extra")));
        assert!(!ref_exists(&mirror, &format!("refs/bases/{r2}")));
        assert!(ref_exists(&mirror, &format!("refs/bases/{r3}")));
        assert!(ref_exists(&mirror, &format!("refs/bases/{r4}")));
        assert!(ref_exists(&mirror, &format!("refs/bases/{r5}")));

        assert!(report
            .deleted
            .iter()
            .any(|d| d.repo_kind == "mirror" && d.ref_name == format!("refs/bases/{r1}")));
        assert!(report
            .deleted
            .iter()
            .any(|d| d.repo_kind == "mirror" && d.ref_name == format!("refs/bases/{r2}")));
        assert!(report.kept.iter().any(|k| {
            k.repo_kind == "mirror"
                && k.ref_name == format!("refs/bases/{r3}")
                && k.reason == "unmerged (done)"
        }));
        assert!(report.kept.iter().any(|k| {
            k.repo_kind == "mirror"
                && k.ref_name == format!("refs/bases/{r4}")
                && k.reason.contains("worktree")
        }));
        assert!(report.kept.iter().any(|k| {
            k.repo_kind == "mirror"
                && k.ref_name == format!("refs/bases/{r5}")
                && k.reason.contains("running")
        }));
        assert!(report.kept.iter().any(|k| {
            k.repo_kind == "mirror" && k.ref_name == format!("refs/bases/{r6}/extra")
        }));

        git(
            &repo,
            &["worktree", "remove", "--force", wt_r4.to_str().unwrap()],
        );
    }

    #[test]
    fn already_cleaned_project_backfills_only_absent_runs_refs_bases_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base_sha) = init_scratch_repo(&root, "repo-c2-backfill");

        let r_done_del = "rc2b11111";
        let r_fail_absent = "rc2b22222";
        let r_int_absent = "rc2b33333";
        let r_done_not_del = "rc2b44444";
        let r_fail_has_poly = "rc2b55555";
        let r_fail_has_agent = "rc2b66666";
        let r_running = "rc2b77777";

        for id in [
            r_done_del,
            r_fail_absent,
            r_int_absent,
            r_done_not_del,
            r_fail_has_poly,
            r_fail_has_agent,
            r_running,
        ] {
            git(
                &mirror,
                &["update-ref", &format!("refs/bases/{id}"), &base_sha],
            );
        }
        // Unknown run id and non-single-segment ref must never be deleted.
        git(&mirror, &["update-ref", "refs/bases/unknown99", &base_sha]);
        git(
            &mirror,
            &["update-ref", "refs/bases/nested/extra", &base_sha],
        );
        // r_fail_has_poly still has polyclave/<runId> -> C1 backfill must NOT touch it.
        git(
            &repo,
            &["branch", &format!("polyclave/{r_fail_has_poly}"), &base_sha],
        );
        // r_fail_has_agent still has agent/<runId>/a1 -> C2 backfill must NOT delete its refs/bases.
        git(
            &mirror,
            &["branch", &format!("agent/{r_fail_has_agent}/a1"), &base_sha],
        );

        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store,
            "t1",
            r_done_del,
            &repo,
            &mirror,
            &base_sha,
            Some(&base_sha),
            "done",
        );
        seed_run(
            &store,
            "t1",
            r_fail_absent,
            &repo,
            &mirror,
            &base_sha,
            None,
            "failed",
        );
        seed_run(
            &store,
            "t1",
            r_int_absent,
            &repo,
            &mirror,
            &base_sha,
            None,
            "interrupted",
        );
        seed_run(
            &store,
            "t1",
            r_done_not_del,
            &repo,
            &mirror,
            &base_sha,
            Some(&base_sha),
            "done",
        );
        seed_run(
            &store,
            "t1",
            r_fail_has_poly,
            &repo,
            &mirror,
            &base_sha,
            None,
            "failed",
        );
        seed_run(
            &store,
            "t1",
            r_fail_has_agent,
            &repo,
            &mirror,
            &base_sha,
            None,
            "failed",
        );
        seed_run(
            &store, "t1", r_running, &repo, &mirror, &base_sha, None, "running",
        );

        // Simulate prior C1 report (without `mirror_bases_pruned`).
        let c1_report = serde_json::json!({
            "deleted": [{
                "repo_kind": "project",
                "run_id": r_done_del,
                "ref_name": format!("refs/heads/polyclave/{r_done_del}"),
                "old_sha": base_sha,
                "reason": "merged in main (git cherry)"
            }],
            "kept": [],
            "errors": []
        });
        assert!(store
            .record_project_branch_cleanup(repo.to_str().unwrap(), &c1_report)
            .unwrap());

        let first = run_one_time_cleanup_all_projects(&store);
        assert_eq!(first.len(), 1);
        let backfill = &first[0].1;
        assert!(backfill.mirror_bases_pruned);

        // Pruned:
        assert!(!ref_exists(&mirror, &format!("refs/bases/{r_done_del}")));
        // Preserved:
        for id in [
            r_fail_absent,
            r_int_absent,
            r_done_not_del,
            r_fail_has_poly,
            r_fail_has_agent,
            r_running,
        ] {
            assert!(
                ref_exists(&mirror, &format!("refs/bases/{id}")),
                "expected kept: {id}"
            );
        }
        // C1 did not re-run: polyclave/r_fail_has_poly still exists.
        assert!(ref_exists(
            &repo,
            &format!("refs/heads/polyclave/{r_fail_has_poly}")
        ));
        assert!(ref_exists(&mirror, "refs/bases/unknown99"));
        assert!(ref_exists(&mirror, "refs/bases/nested/extra"));

        // Combined report recorded once in store.
        let stored_record = store
            .project_branch_cleanup_report(repo.to_str().unwrap())
            .unwrap()
            .unwrap();
        let combined: BranchCleanupReport = serde_json::from_value(stored_record.report).unwrap();
        assert!(combined.mirror_bases_pruned);
        assert!(combined
            .deleted
            .iter()
            .any(|d| d.ref_name == format!("refs/heads/polyclave/{r_done_del}")));
        assert!(combined
            .deleted
            .iter()
            .any(|d| d.ref_name == format!("refs/bases/{r_done_del}")));
        assert!(combined
            .kept
            .iter()
            .any(|k| k.ref_name == format!("refs/bases/{r_done_not_del}")
                && k.reason == "legacy delivery evidence missing"));

        // Second run does NOTHING, even if another failed run's refs/bases exists.
        let r_later_fail = "rc2b99999";
        git(
            &mirror,
            &[
                "update-ref",
                &format!("refs/bases/{r_later_fail}"),
                &base_sha,
            ],
        );
        seed_run(
            &store,
            "t1",
            r_later_fail,
            &repo,
            &mirror,
            &base_sha,
            None,
            "failed",
        );
        let second = run_one_time_cleanup_all_projects(&store);
        assert!(second.is_empty());
        assert!(ref_exists(&mirror, &format!("refs/bases/{r_later_fail}")));
    }

    #[test]
    fn fresh_one_time_cleanup_prunes_mirror_bases_for_deleted_and_absent_failed_runs() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base_sha) = init_scratch_repo(&root, "repo-c2-fresh");

        let r_fail = "rc2f11111";
        let r_fail_merged = "rc2fmerged";
        let r_fail_absent = "rc2f22222";
        let r_cherry = "rc2f33333";
        let r_unmerged = "rc2f44444";
        let r_wt = "rc2f55555";

        let _ = make_commit_on(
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
        let c_fail_merged = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base_sha,
            "src/fm.rs",
            "pub fn fm() {}\n",
            "fm",
            r_fail_merged,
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
        let _ = make_commit_on(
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
        git(&repo, &["cherry-pick", &c_cherry]);
        git(&repo, &["cherry-pick", &c_fail_merged]);

        for id in [
            r_fail,
            r_fail_merged,
            r_fail_absent,
            r_cherry,
            r_unmerged,
            r_wt,
        ] {
            git(
                &mirror,
                &["update-ref", &format!("refs/bases/{id}"), &base_sha],
            );
        }

        let wt_dir = root.join("wt-c2-fresh");
        git(
            &repo,
            &[
                "worktree",
                "add",
                wt_dir.to_str().unwrap(),
                &format!("polyclave/{r_wt}"),
            ],
        );

        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store, "t1", r_fail, &repo, &mirror, &base_sha, None, "failed",
        );
        seed_run(
            &store,
            "t1",
            r_fail_merged,
            &repo,
            &mirror,
            &base_sha,
            None,
            "failed",
        );
        seed_run(
            &store,
            "t1",
            r_fail_absent,
            &repo,
            &mirror,
            &base_sha,
            None,
            "failed",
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

        let ran = run_one_time_cleanup_all_projects(&store);
        assert_eq!(ran.len(), 1);
        let report = &ran[0].1;
        assert!(report.mirror_bases_pruned);

        for id in [r_fail_merged, r_fail_absent, r_cherry] {
            assert!(
                !ref_exists(&mirror, &format!("refs/bases/{id}")),
                "expected pruned: {id}"
            );
        }
        for id in [r_fail, r_unmerged, r_wt] {
            assert!(
                ref_exists(&mirror, &format!("refs/bases/{id}")),
                "expected kept: {id}"
            );
        }
        assert!(report.kept.iter().any(|k| {
            k.repo_kind == "mirror"
                && k.ref_name == format!("refs/bases/{r_unmerged}")
                && k.reason == "unmerged (done)"
        }));
        assert!(report.kept.iter().any(|k| {
            k.repo_kind == "mirror"
                && k.ref_name == format!("refs/bases/{r_wt}")
                && k.reason.contains("worktree")
        }));

        assert!(run_one_time_cleanup_all_projects(&store).is_empty());

        git(
            &repo,
            &["worktree", "remove", "--force", wt_dir.to_str().unwrap()],
        );
    }

    #[test]
    fn absent_failed_branch_with_unmerged_attempt_keeps_attempt_and_base() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "repo-absent-attempt");
        let id = "rabsent1";
        make_commit_on(
            &root,
            &repo,
            &mirror,
            &base,
            "src/new.rs",
            "pub fn new() {}\n",
            "new",
            id,
            1,
            false,
        );
        git(&mirror, &["update-ref", &format!("refs/bases/{id}"), &base]);
        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(&store, "t1", id, &repo, &mirror, &base, None, "failed");
        let reports = run_one_time_cleanup_all_projects(&store);
        let report = &reports[0].1;
        assert!(ref_exists(&mirror, &format!("refs/heads/agent/{id}/a1")));
        assert!(ref_exists(&mirror, &format!("refs/bases/{id}")));
        assert!(report.kept.iter().any(
            |entry| entry.run_id.as_deref() == Some(id) && entry.reason == "unmerged (failed)"
        ));
    }

    #[test]
    fn local_job_merge_keeps_done_and_failed_commits_absent_from_main() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "repo-job-not-main");
        let done = "rdonejob";
        let failed = "rfailedjob";
        let head = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base,
            "src/done.rs",
            "pub fn done() {}\n",
            "done",
            done,
            1,
            true,
        );
        let failed_head = make_commit_on(
            &root,
            &repo,
            &mirror,
            &base,
            "src/failed.rs",
            "pub fn failed() {}\n",
            "failed",
            failed,
            1,
            true,
        );
        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store,
            "t-job",
            done,
            &repo,
            &mirror,
            &base,
            Some(&head),
            "done",
        );
        seed_run(
            &store,
            "t-job",
            failed,
            &repo,
            &mirror,
            &base,
            Some(&failed_head),
            "failed",
        );
        let gate = store
            .create_job_branch_pr_gate(
                polyclave_store::NewJobBranchPrGate {
                    run_id: done.into(),
                    ticket_id: "t-job".into(),
                    repo_slug: "local/repo".into(),
                    job_branch: "lead/job".into(),
                    base_branch: "main".into(),
                    base_sha: base,
                    head_sha: head.clone(),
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
        store.await_human_approval(&gate.id, &head).unwrap();
        let merged = store
            .record_local_job_branch_merged(&gate.id, &head, &head, "merged")
            .unwrap();
        let report = cleanup_after_confirmed_merge(&store, &merged);
        for (id, reason) in [(done, "unmerged (done)"), (failed, "unmerged (failed)")] {
            assert!(ref_exists(&repo, &format!("refs/heads/polyclave/{id}")));
            assert!(ref_exists(&mirror, &format!("refs/heads/agent/{id}/a1")));
            assert!(report
                .kept
                .iter()
                .any(|entry| entry.run_id.as_deref() == Some(id) && entry.reason == reason));
        }
        git(&repo, &["update-ref", "refs/heads/main", &head]);
        let report = cleanup_after_confirmed_merge(&store, &merged);
        assert!(!ref_exists(&repo, &format!("refs/heads/polyclave/{done}")));
        assert!(ref_exists(&repo, &format!("refs/heads/polyclave/{failed}")));
        assert!(ref_exists(
            &mirror,
            &format!("refs/heads/agent/{failed}/a1")
        ));
        assert!(report
            .kept
            .iter()
            .any(|entry| entry.run_id.as_deref() == Some(failed)
                && entry.reason == "unmerged (failed)"));
    }

    #[tokio::test]
    async fn approve_keeps_refs_for_head_mismatch_and_rejected_merge() {
        for rejected in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = canonical_real_path(dir.path()).unwrap();
            let (repo, mirror, base) = init_scratch_repo(&root, "approval");
            let id = "ra1111111";
            let head = make_commit_on(
                &root, &repo, &mirror, &base, "src/a.rs", "a\n", "a", id, 1, true,
            );
            git(&mirror, &["update-ref", &format!("refs/bases/{id}"), &base]);
            let store = Store::open(root.join("state.sqlite")).unwrap();
            seed_run(
                &store,
                "t-a",
                id,
                &repo,
                &mirror,
                &base,
                Some(if rejected { &head } else { &base }),
                "done",
            );
            store
                .write(move |db| {
                    polyclave_store::insert_run_origin_snapshot(
                        db,
                        id,
                        &polyclave_store::OriginSnapshot {
                            urls: vec!["https://github.com/org/repo.git".into()],
                            push_urls: Vec::new(),
                        },
                    )
                })
                .unwrap();
            let scm = Arc::new(FakeMergeScm {
                base_sha: base.clone(),
                head_sha: head.clone(),
                merged: AtomicBool::new(false),
                merge_calls: Mutex::new(if rejected {
                    vec!["reject".into()]
                } else {
                    Vec::new()
                }),
            });
            let deps = PrGateDeps {
                store: store.clone(),
                scm,
                reviewer: Arc::new(ApproveAllReviewer),
                worker_revise: None,
                pusher: Arc::new(NoopPusher),
                check_runner: None,
            };
            let gate = run_pr_gate(
                &deps,
                RunPrGateRequest {
                    kind: PrGateKind::PerRun,
                    scm_policy: ScmPolicy::SingleAccount,
                    merger_login: None,
                    review_mode: Some(ReviewMode::DailyHeterogeneous),
                    max_revise_rounds: None,
                    run_id: id.into(),
                    hub_session_id: Some("hub".into()),
                    repo_cwd: Some(repo.clone()),
                    cargo_target_dir: None,
                    mirror_path: mirror.clone(),
                    repo_slug: "org/repo".into(),
                    branch: format!("polyclave/{id}"),
                    base_branch: "main".into(),
                    base_sha: base,
                    head_sha: head.clone(),
                    pr_title: "Run".into(),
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
            let result = approve_pr_gate(&deps, &gate.id, &head, Some("hub")).await;
            assert_eq!(result.is_err(), rejected);
            let record = store
                .list_merge_branch_cleanups()
                .unwrap()
                .into_iter()
                .find(|entry| entry.gate_id == gate.id)
                .unwrap();
            let report: BranchCleanupReport = serde_json::from_value(record.report).unwrap();
            let expected = if rejected { "PR not merged" } else { "PR head" };
            for (repository, name) in [
                (&repo, format!("refs/heads/polyclave/{id}")),
                (&mirror, format!("refs/heads/agent/{id}/a1")),
                (&mirror, format!("refs/bases/{id}")),
            ] {
                assert!(ref_exists(repository, &name), "{name}");
                assert!(
                    report
                        .kept
                        .iter()
                        .any(|entry| entry.ref_name == name && entry.reason.contains(expected)),
                    "{name}: {report:?}"
                );
            }
            assert!(report.deleted.is_empty());
        }
    }

    #[tokio::test]
    async fn scm_observer_keeps_refs_for_unconfirmed_merge_conditions() {
        for (merged, mismatch, wrong_merger, expected) in [
            (true, true, false, "PR head"),
            (false, false, false, "PR not merged"),
            (true, false, true, "designated merger"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = canonical_real_path(dir.path()).unwrap();
            let (repo, mirror, base) = init_scratch_repo(&root, "observe");
            let id = "ra1111111";
            let head = make_commit_on(
                &root, &repo, &mirror, &base, "src/a.rs", "a\n", "a", id, 1, true,
            );
            git(&mirror, &["update-ref", &format!("refs/bases/{id}"), &base]);
            let store = Store::open(root.join("state.sqlite")).unwrap();
            seed_run(
                &store,
                "t-a",
                id,
                &repo,
                &mirror,
                &base,
                Some(if mismatch { &base } else { &head }),
                "done",
            );
            let gate = store
                .create_pr_gate_with_policy(
                    polyclave_store::NewPrGate {
                        run_id: id.into(),
                        repo_slug: "org/repo".into(),
                        branch: format!("polyclave/{id}"),
                        base_sha: base.clone(),
                        head_sha: head.clone(),
                        touched_paths: vec![],
                    },
                    Some("daily_heterogeneous".into()),
                    Some(ScmPolicy::DesignatedMerger),
                    Some(if wrong_merger { "other" } else { "merger" }.into()),
                )
                .unwrap();
            store
                .record_pr_opened(&gate.id, 7, "https://example.invalid/pr/7")
                .unwrap();
            store
                .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingMerger)
                .unwrap();
            store.record_merger_comment(&gate.id, &head).unwrap();
            let scm = FakeMergeScm {
                base_sha: base.clone(),
                head_sha: head,
                merged: AtomicBool::new(merged),
                merge_calls: Mutex::new(Vec::new()),
            };
            ScmObserver::new(store.clone(), Arc::new(scm))
                .poll_once()
                .await
                .unwrap();
            let record = store
                .list_merge_branch_cleanups()
                .unwrap()
                .into_iter()
                .find(|entry| entry.gate_id == gate.id)
                .unwrap();
            let report: BranchCleanupReport = serde_json::from_value(record.report).unwrap();
            for (repository, name) in [
                (&repo, format!("refs/heads/polyclave/{id}")),
                (&mirror, format!("refs/heads/agent/{id}/a1")),
                (&mirror, format!("refs/bases/{id}")),
            ] {
                assert!(ref_exists(repository, &name), "{name}");
                assert!(
                    report
                        .kept
                        .iter()
                        .any(|entry| entry.ref_name == name && entry.reason.contains(expected)),
                    "{name}: {report:?}"
                );
            }
            assert!(report.deleted.is_empty());
            if wrong_merger {
                let merged = store.pr_gate(&gate.id).unwrap();
                assert_eq!(merged.status, PrGateStatus::Merged);
                assert!(store.auto_close_ticket_if_settled("t-a").unwrap().is_none());
                // Even a later automatic cleanup that sees a reachable result
                // may not erase the evidence before this anomaly is resolved.
                git(&repo, &["update-ref", "refs/heads/main", &merged.head_sha]);
                let replay = cleanup_after_confirmed_merge(&store, &merged);
                assert!(replay.deleted.is_empty());
                run_one_time_cleanup_for_project(&store, &repo);
                assert!(ref_exists(&repo, &format!("refs/heads/polyclave/{id}")));
                assert!(ref_exists(&mirror, &format!("refs/heads/agent/{id}/a1")));
                assert!(ref_exists(&mirror, &format!("refs/bases/{id}")));
            }
        }
    }

    #[test]
    fn per_run_cleanup_keeps_divergent_agent_ref_and_base() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "divergent");
        let id = "ra1111111";
        let head = make_commit_on(
            &root, &repo, &mirror, &base, "src/a.rs", "a\n", "a", id, 1, true,
        );
        make_commit_on(
            &root, &repo, &mirror, &base, "src/b.rs", "b\n", "b", id, 2, false,
        );
        git(&mirror, &["update-ref", &format!("refs/bases/{id}"), &base]);
        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store,
            "t-a",
            id,
            &repo,
            &mirror,
            &base,
            Some(&head),
            "done",
        );
        let gate = store
            .create_pr_gate_with_policy(
                polyclave_store::NewPrGate {
                    run_id: id.into(),
                    repo_slug: "org/repo".into(),
                    branch: format!("polyclave/{id}"),
                    base_sha: base,
                    head_sha: head,
                    touched_paths: vec![],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::SingleAccount),
                None,
            )
            .unwrap();
        store
            .record_pr_opened(&gate.id, 7, "https://example.invalid/pr/7")
            .unwrap();
        let merged = store
            .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
            .unwrap();
        let report = cleanup_after_confirmed_merge(&store, &merged);
        for (repository, name) in [
            (&repo, format!("refs/heads/polyclave/{id}")),
            (&mirror, format!("refs/heads/agent/{id}/a1")),
            (&mirror, format!("refs/heads/agent/{id}/a2")),
            (&mirror, format!("refs/bases/{id}")),
        ] {
            assert!(ref_exists(repository, &name), "{name}");
            assert!(report
                .kept
                .iter()
                .any(|entry| entry.ref_name == name && entry.reason.contains("agent ref")));
        }
        assert!(report.deleted.is_empty());
    }

    #[test]
    fn per_run_cleanup_keeps_refs_when_result_differs_from_merged_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "mismatch");
        let id = "ra1111111";
        let head = make_commit_on(
            &root, &repo, &mirror, &base, "src/a.rs", "a\n", "a", id, 1, true,
        );
        git(&mirror, &["update-ref", &format!("refs/bases/{id}"), &base]);
        let store = Store::open(root.join("state.sqlite")).unwrap();
        seed_run(
            &store,
            "t-a",
            id,
            &repo,
            &mirror,
            &base,
            Some(&base),
            "done",
        );
        let gate = store
            .create_pr_gate_with_policy(
                polyclave_store::NewPrGate {
                    run_id: id.into(),
                    repo_slug: "org/repo".into(),
                    branch: format!("polyclave/{id}"),
                    base_sha: base.clone(),
                    head_sha: head,
                    touched_paths: vec![],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::SingleAccount),
                None,
            )
            .unwrap();
        store
            .record_pr_opened(&gate.id, 7, "https://example.invalid/pr/7")
            .unwrap();
        let merged = store
            .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
            .unwrap();
        let report = cleanup_after_confirmed_merge(&store, &merged);
        for (repository, name) in [
            (&repo, format!("refs/heads/polyclave/{id}")),
            (&mirror, format!("refs/heads/agent/{id}/a1")),
            (&mirror, format!("refs/bases/{id}")),
        ] {
            assert!(ref_exists(repository, &name), "{name}");
            assert!(report.kept.iter().any(|entry| entry.ref_name == name
                && entry.reason.contains("PR head")
                && entry.reason.contains("run result")));
        }
        assert!(report.deleted.is_empty());
    }
    #[test]
    fn cleanup_rejects_merge_only_content_in_project_and_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "merges");
        let store = Store::open(root.join("ledger")).unwrap();
        let landed = make_commit_on(
            &root, &repo, &mirror, &base, "left", "left", "left", "left", 1, true,
        );
        git(&repo, &["merge", "--ff-only", &landed]);
        std::fs::write(repo.join("only-in-merge"), "preserve me").unwrap();
        git(&repo, &["add", "only-in-merge"]);
        let tree = git(&repo, &["write-tree"]);
        let tip = git(
            &repo,
            &[
                "commit-tree",
                &tree,
                "-p",
                &landed,
                "-p",
                &base,
                "-m",
                "resolution",
            ],
        );
        let mirror_ref = "refs/heads/agent/unique/a1";
        git(&repo, &["branch", "polyclave/unique", &tip]);
        git(
            &mirror,
            &[
                "fetch",
                "--no-tags",
                repo.to_str().unwrap(),
                &format!("{tip}:{mirror_ref}"),
            ],
        );
        git(&mirror, &["update-ref", "refs/bases/unique", &base]);
        seed_run(
            &store,
            "t",
            "unique",
            &repo,
            &mirror,
            &base,
            Some(&tip),
            "done",
        );
        seed_run(
            &store,
            "t",
            "left",
            &repo,
            &mirror,
            &base,
            Some(&landed),
            "done",
        );
        // Also check the mirror-only path without a local result SHA.
        git(&mirror, &["branch", "agent/unique2/a1", &tip]);
        seed_run(
            &store, "t", "unique2", &repo, &mirror, &base, None, "failed",
        );
        let report = run_one_time_cleanup_for_project(&store, &repo).unwrap();
        for (path, name) in [
            (&repo, "refs/heads/polyclave/unique"),
            (&mirror, mirror_ref),
            (&mirror, "refs/bases/unique"),
            (&mirror, "refs/heads/agent/unique2/a1"),
        ] {
            assert!(ref_exists(path, name), "unlanded {name}");
            assert!(report.kept.iter().any(|r| r.ref_name == name));
        }
        assert!(!ref_exists(&repo, "refs/heads/polyclave/left"));
        assert!(!ref_exists(&mirror, "refs/heads/agent/left/a1"));
    }

    #[test]
    fn cleanup_pins_recorded_non_default_target_and_never_falls_back_to_main() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "delivery");
        let store = Store::open(root.join("ledger")).unwrap();
        let head = make_commit_on(
            &root, &repo, &mirror, &base, "feature", "yes", "feature", "rjob", 1, true,
        );
        git(&repo, &["branch", "release", &head]);
        seed_run(
            &store,
            "ticket",
            "rjob",
            &repo,
            &mirror,
            &base,
            Some(&head),
            "done",
        );
        let gate = store
            .create_job_branch_pr_gate(
                polyclave_store::NewJobBranchPrGate {
                    run_id: "rjob".into(),
                    ticket_id: "ticket".into(),
                    repo_slug: "local/repo".into(),
                    job_branch: "lead/job".into(),
                    base_branch: "release".into(),
                    base_sha: base.clone(),
                    head_sha: head.clone(),
                    touched_paths: vec!["feature".into()],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::LocalOnly),
                None,
            )
            .unwrap();
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
            .unwrap();
        store.await_human_approval(&gate.id, &head).unwrap();
        let merged = store
            .record_local_job_branch_merged(&gate.id, &head, &head, "merged")
            .unwrap();
        // main happens to contain it, but the actual destination has moved.
        git(&repo, &["merge", "--ff-only", &head]);
        git(&repo, &["update-ref", "refs/heads/release", &base, &head]);
        for report in [
            cleanup_after_confirmed_merge(&store, &merged),
            run_one_time_cleanup_for_project(&store, &repo).unwrap(),
        ] {
            assert!(report.deleted.is_empty(), "{report:?}");
            assert!(ref_exists(&repo, "refs/heads/polyclave/rjob"));
            assert!(ref_exists(&mirror, "refs/heads/agent/rjob/a1"));
        }
        git(&repo, &["update-ref", "refs/heads/release", &head, &base]);
        git(&repo, &["update-ref", "refs/heads/main", &base, &head]);
        let mut missing = merged.clone();
        missing.merged_sha = None;
        assert!(cleanup_after_confirmed_merge(&store, &missing)
            .deleted
            .is_empty());
        let report = cleanup_after_confirmed_merge(&store, &merged);
        assert!(
            !ref_exists(&repo, "refs/heads/polyclave/rjob"),
            "{report:?}"
        );
        assert!(!ref_exists(&mirror, "refs/heads/agent/rjob/a1"));
    }
    /// A job of two Runs, squashed by GitHub as PR 7: `r1` landed as it is, `r2`
    /// was cherry-picked onto it, and `left` never became part of the job.
    struct HostedJob {
        _dir: tempfile::TempDir,
        root: PathBuf,
        repo: PathBuf,
        mirror: PathBuf,
        base: String,
        head: String,
        store: Store,
        gate: PrGateDto,
    }

    const HOSTED_JOB: &str = "refs/heads/lead/hosted";

    /// `journal`: record the merge as a delivery does, or only as a status.
    fn hosted_job(journal: bool) -> HostedJob {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "hosted");
        let store = Store::open(root.join("ledger")).unwrap();
        let commit = |id: &str| {
            let file = format!("src/{id}.rs");
            make_commit_on(&root, &repo, &mirror, &base, &file, "//\n", id, id, 1, true)
        };
        let (one, two, left) = (commit("r1"), commit("r2"), commit("left"));
        git(&repo, &["checkout", "--detach", &one]);
        git(&repo, &["cherry-pick", &two]);
        let head = git(&repo, &["rev-parse", "HEAD"]);
        assert_ne!(head, two);
        git(&repo, &["update-ref", HOSTED_JOB, &head]);
        git(&repo, &["checkout", "main"]);
        for (id, sha) in [("r1", &one), ("r2", &two), ("left", &left)] {
            seed_run(&store, "t", id, &repo, &mirror, &base, Some(sha), "done");
        }
        let gate = store
            .create_job_branch_pr_gate(
                polyclave_store::NewJobBranchPrGate {
                    run_id: "r1".into(),
                    ticket_id: "t".into(),
                    repo_slug: "org/repo".into(),
                    job_branch: "lead/hosted".into(),
                    base_branch: "main".into(),
                    base_sha: base.clone(),
                    head_sha: head.clone(),
                    touched_paths: vec![],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::SingleAccount),
                None,
            )
            .unwrap();
        let gate = store
            .record_pr_opened(&gate.id, 7, "https://example.invalid/pr/7")
            .unwrap();
        let gate = if journal {
            // The squash commit is not in this repository.
            let squash = "f".repeat(40);
            crate::settlement::checkpoint_hosted(&store, &gate, &squash, None, false)
                .unwrap()
                .0
        } else {
            store
                .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
                .unwrap()
        };
        HostedJob {
            _dir: dir,
            root,
            repo,
            mirror,
            base,
            head,
            store,
            gate,
        }
    }

    #[test]
    fn hosted_job_squash_deletes_contained_runs_and_the_local_job_branch_only() {
        let job = hosted_job(true);
        let tracking = "refs/remotes/origin/lead/hosted";
        let remote = job.root.join("github.git");
        git(
            &job.root,
            &["init", "--bare", "--template=", remote.to_str().unwrap()],
        );
        git(
            &job.repo,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(&job.repo, &["push", "origin", "lead/hosted"]);
        assert!(ref_exists(&job.repo, tracking));

        let report = cleanup_after_confirmed_merge(&job.store, &job.gate);
        assert!(report.errors.is_empty(), "{report:?}");
        for id in ["r1", "r2"] {
            let (local, attempt) = (
                format!("refs/heads/polyclave/{id}"),
                format!("refs/heads/agent/{id}/a1"),
            );
            assert!(!ref_exists(&job.repo, &local), "{report:?}");
            assert!(!ref_exists(&job.mirror, &attempt), "{report:?}");
        }
        assert!(!ref_exists(&job.repo, HOSTED_JOB));
        assert!(report
            .deleted
            .iter()
            .any(|d| d.ref_name == HOSTED_JOB && d.old_sha == job.head && d.run_id.is_none()));
        // Work outside the merged head stays, and so does everything remote.
        assert!(ref_exists(&job.repo, "refs/heads/polyclave/left"));
        assert!(ref_exists(&job.mirror, "refs/heads/agent/left/a1"));
        assert_eq!(report.pending_confirmation, ["left"]);
        assert!(ref_exists(&job.repo, tracking));
        assert_eq!(git(&remote, &["rev-parse", HOSTED_JOB]), job.head);
        assert_eq!(git(&job.repo, &["rev-parse", "main"]), job.base);

        // A second pass has nothing left to do.
        let again = cleanup_after_confirmed_merge(&job.store, &job.gate);
        assert!(
            again.deleted.is_empty() && again.errors.is_empty(),
            "{again:?}"
        );
    }

    #[test]
    fn hosted_job_cleanup_keeps_a_moved_or_checked_out_job_branch() {
        for moved in [true, false] {
            let job = hosted_job(true);
            if moved {
                git(&job.repo, &["update-ref", HOSTED_JOB, &job.base]);
            } else {
                git(&job.repo, &["checkout", "lead/hosted"]);
            }
            let report = cleanup_after_confirmed_merge(&job.store, &job.gate);
            assert!(report.errors.is_empty(), "{report:?}");
            assert!(ref_exists(&job.repo, HOSTED_JOB), "moved={moved}");
            assert!(report.kept.iter().any(|k| k.ref_name == HOSTED_JOB));
            // The Runs are proven by the merged head, not by that branch.
            assert!(!ref_exists(&job.repo, "refs/heads/polyclave/r1"));
            assert!(!ref_exists(&job.repo, "refs/heads/polyclave/r2"));
        }
    }

    #[test]
    fn hosted_job_cleanup_needs_the_recorded_delivery() {
        let job = hosted_job(false);
        let report = cleanup_after_confirmed_merge(&job.store, &job.gate);
        assert!(report.deleted.is_empty(), "{report:?}");
        assert!(ref_exists(&job.repo, HOSTED_JOB));

        // Nor does a snapshot that is not the recorded gate prove anything.
        let job = hosted_job(true);
        let mut other = job.gate.clone();
        other.head_sha = job.base.clone();
        let report = cleanup_after_confirmed_merge(&job.store, &other);
        assert!(report.deleted.is_empty(), "{report:?}");
        assert!(ref_exists(&job.repo, HOSTED_JOB));
    }

    #[test]
    fn startup_cleanup_never_borrows_another_projects_same_named_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "owner");
        let (other, _, _) = init_scratch_repo(&root, "other");
        git(&other, &["fetch", repo.to_str().unwrap(), &base]);
        git(&other, &["update-ref", "refs/heads/main", &base]);
        git(&other, &["branch", "polyclave/same", &base]);
        git(&mirror, &["branch", "agent/same/a1", &base]);
        git(&mirror, &["update-ref", "refs/bases/same", &base]);
        let store = Store::open(root.join("ledger")).unwrap();
        seed_run(
            &store,
            "t",
            "same",
            &repo,
            &mirror,
            &base,
            Some(&base),
            "done",
        );
        let report = run_one_time_cleanup_for_project(&store, &other).unwrap();
        assert!(report.deleted.is_empty(), "{report:?}");
        assert!(ref_exists(&other, "refs/heads/polyclave/same"));
        assert!(ref_exists(&mirror, "refs/heads/agent/same/a1"));
        assert!(ref_exists(&mirror, "refs/bases/same"));
    }
    #[test]
    fn maintenance_preserves_retry_across_restart_and_batch_removal() {
        use polyclave_core::{
            mirror::MirrorManager,
            runs::{Resolution, RunManager},
        };
        use polyclave_proto::TurnMode;
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, _, base) = init_scratch_repo(&root, "retry");
        let store = Store::open(root.join("ledger")).unwrap();
        let manager = Arc::new(MirrorManager::new(&root).unwrap());
        let id = "rdeadbeef";
        let run = manager.admit(&repo, id, "main").unwrap();
        seed_run(
            &store,
            "retry",
            id,
            &repo,
            &run.mirror,
            &base,
            None,
            "pending",
        );
        let runs = RunManager::new(store.clone(), manager);
        let first = runs.begin(id, TurnMode::Start).unwrap();
        std::fs::write(first.workspace.cwd.join("result"), b"only copy").unwrap();
        store
            .write(move |db| {
                db.execute("UPDATE runs SET status='needs_review' WHERE id=?1", [id])?;
                db.execute(
                    "UPDATE attempts SET status='cancelled' WHERE run_id=?1",
                    [id],
                )?;
                Ok(())
            })
            .unwrap();
        runs.resolve(id, Resolution::AllowRetry, "retain old generation")
            .unwrap();
        // An unrelated, proven delivery can go away in the same pass.
        let delivered = "r12345678";
        git(&repo, &["branch", &format!("polyclave/{delivered}"), &base]);
        git(
            &run.mirror,
            &["update-ref", &format!("refs/bases/{delivered}"), &base],
        );
        seed_run(
            &store,
            "delivered",
            delivered,
            &repo,
            &run.mirror,
            &base,
            Some(&base),
            "done",
        );
        drop(runs);
        drop(store);
        let store = Store::open(root.join("ledger")).unwrap();
        let reports = run_one_time_cleanup_all_projects(&store);
        assert!(!ref_exists(
            &repo,
            &format!("refs/heads/polyclave/{delivered}")
        ));
        assert!(!ref_exists(&run.mirror, &format!("refs/bases/{delivered}")));
        assert!(ref_exists(&run.mirror, &run.base_ref()), "{reports:?}");
        let runs = RunManager::new(store, Arc::new(MirrorManager::new(&root).unwrap()));
        let retry = runs.begin(id, TurnMode::Retry).unwrap();
        assert_eq!(retry.attempt.attempt_no, 2);
        assert_eq!(git(&retry.workspace.cwd, &["rev-parse", "HEAD"]), base);
        assert_eq!(
            std::fs::read(first.workspace.cwd.join("result")).unwrap(),
            b"only copy"
        );
    }

    #[test]
    fn maintenance_never_drops_a_base_while_a_checked_out_mirror_attempt_survives() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "busy");
        let id = "r12345678";
        let head = make_commit_on(
            &root, &repo, &mirror, &base, "file", "ok", "change", id, 1, true,
        );
        git(&mirror, &["update-ref", &format!("refs/bases/{id}"), &base]);
        git(
            &mirror,
            &[
                "worktree",
                "add",
                root.join("busy-attempt").to_str().unwrap(),
                &format!("agent/{id}/a1"),
            ],
        );
        let store = Store::open(root.join("ledger")).unwrap();
        seed_run(&store, "t", id, &repo, &mirror, &base, Some(&head), "done");
        let gate = store
            .create_pr_gate_with_policy(
                polyclave_store::NewPrGate {
                    run_id: id.into(),
                    repo_slug: "org/repo".into(),
                    branch: format!("polyclave/{id}"),
                    base_sha: base,
                    head_sha: head,
                    touched_paths: vec![],
                },
                Some("daily_heterogeneous".into()),
                Some(ScmPolicy::SingleAccount),
                None,
            )
            .unwrap();
        store
            .record_pr_opened(&gate.id, 7, "https://example.invalid/pr/7")
            .unwrap();
        let merged = store
            .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
            .unwrap();
        let report = cleanup_after_confirmed_merge(&store, &merged);
        assert!(!ref_exists(&repo, &format!("refs/heads/polyclave/{id}")));
        assert!(ref_exists(&mirror, &format!("refs/heads/agent/{id}/a1")));
        assert!(
            ref_exists(&mirror, &format!("refs/bases/{id}")),
            "{report:?}"
        );
        assert!(report
            .kept
            .iter()
            .any(|r| r.ref_name == format!("refs/bases/{id}")));
    }

    #[test]
    fn maintenance_rejects_replaced_baseline_and_retains_unsettled_ledger_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_real_path(dir.path()).unwrap();
        let (repo, mirror, base) = init_scratch_repo(&root, "changed");
        let store = Store::open(root.join("ledger")).unwrap();
        let tip = make_commit_on(
            &root, &repo, &mirror, &base, "file", "unique", "change", "another", 1, false,
        );
        git(&mirror, &["update-ref", "refs/bases/replaced", &tip]);
        git(&mirror, &["update-ref", "refs/bases/active", &base]);
        seed_run(
            &store, "t", "replaced", &repo, &mirror, &base, None, "failed",
        );
        seed_run(&store, "t", "active", &repo, &mirror, &base, None, "failed");
        store.write(|db|{
            db.execute("INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at) VALUES('active',1,'agent/active/a1','isolated','prepared','now')",[])?;
            Ok(())
        }).unwrap();
        let reports = run_one_time_cleanup_all_projects(&store);
        for name in ["refs/bases/replaced", "refs/bases/active"] {
            assert!(ref_exists(&mirror, name), "{reports:?}");
            assert!(reports[0].1.kept.iter().any(|r| r.ref_name == name));
        }
    }
}
