//! D08 combination verification for stage-branch and per-ticket delivery.
//!
//! [`verify_stage_combination`] builds the exact commit that would result from
//! integrating the candidates onto the target. It works in a private scratch
//! repository that borrows the real repository's objects read-only through git
//! alternates, so the real repository gains no refs, objects or worktree
//! metadata. Commit identities are deterministic: repeating the call with the
//! same inputs reproduces the same SHAs. The function never moves a branch and
//! never runs the project gate; `requires_full_gate_on_combined_sha` tells the
//! caller that evidence for the separate candidates does not cover the result.
//!
//! [`verify_and_materialize_stage_combination`] also keeps the verified commit
//! for one gate, so that the gate can review, check and deliver it. It writes
//! only a ref below `refs/polyclave/`, never a branch.
// The receipt is the error value callers persist, so it is returned unboxed.
#![allow(clippy::result_large_err)]

use crate::{
    pr_gate::{clean_git, is_full_oid},
    scm::valid_branch_name,
};
use polyclave_os::resolve_cli_binary;
use polyclave_proto::delivery_receipt::{
    FailureCategory, ProtectedActionTier, StructuredFailureReceipt,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const COMMITTER_NAME: &str = "Polyclave Hub";
const COMMITTER_EMAIL: &str = "hub@example.invalid";
const SCRATCH_DIR_ATTEMPTS: usize = 16;
static SCRATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Check files out byte for byte. Without this, end-of-line or filter
/// attributes committed in the project could make an untouched checkout dirty.
const SCRATCH_ATTRIBUTES: &str = "* -text !eol !filter !ident !working-tree-encoding\n";

type Verified<T> = Result<T, StructuredFailureReceipt>;

/// Where candidates are delivered, with the tips the caller verified.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeliveryTarget {
    PerTicketMain {
        main_branch: String,
        expected_main_sha: String,
    },
    StageBranch {
        stage_branch: String,
        expected_stage_sha: String,
        base_main: String,
        expected_main_sha: String,
    },
}

impl DeliveryTarget {
    /// The tip that candidates are integrated onto.
    fn integration_base(&self) -> &str {
        match self {
            Self::PerTicketMain {
                expected_main_sha, ..
            } => expected_main_sha,
            Self::StageBranch {
                expected_stage_sha, ..
            } => expected_stage_sha,
        }
    }

    pub(crate) fn expected_tips(&self) -> Vec<(&str, &str)> {
        match self {
            Self::PerTicketMain {
                main_branch,
                expected_main_sha,
            } => vec![(main_branch, expected_main_sha)],
            Self::StageBranch {
                stage_branch,
                expected_stage_sha,
                base_main,
                expected_main_sha,
            } => vec![
                (stage_branch, expected_stage_sha),
                (base_main, expected_main_sha),
            ],
        }
    }
}

/// One ticket's commits, `base_sha..head_sha`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageTicketCandidate {
    pub ticket_id: String,
    pub base_sha: String,
    pub head_sha: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageCombinationResult {
    pub target: DeliveryTarget,
    pub combined_head_sha: String,
    pub combined_tree_sha: String,
    pub integrated_tickets: Vec<String>,
    pub requires_full_gate_on_combined_sha: bool,
}

/// The gate whose candidate the combined commit becomes.
#[derive(Clone, Debug)]
pub struct CombinationGate {
    pub gate_id: String,
    /// The bare repository that the gate reviews, checks and delivers from.
    pub mirror: PathBuf,
    /// The range the gate reviews starts at `base_sha`, the tip of `base_branch`.
    pub base_branch: String,
    pub base_sha: String,
    /// Only a job-branch gate can deliver more than its own Run.
    pub is_job_branch: bool,
    /// The gate is already bound, so any later combination replaces its commit.
    pub is_bound: bool,
}

/// The ref in the project repository that keeps the gate's combined commit.
pub fn combined_ref(gate_id: &str) -> String {
    format!("refs/polyclave/gates/{gate_id}/combined")
}

/// Integrate `candidates` in order onto `target` in isolation and return the
/// exact combined commit and tree. Blocks on local git; it uses no network.
pub fn verify_stage_combination(
    repo_dir: &Path,
    target: &DeliveryTarget,
    candidates: &[StageTicketCandidate],
) -> Verified<StageCombinationResult> {
    combine(repo_dir, target, candidates).map(|(result, _)| result)
}

/// Like [`verify_stage_combination`], and stores the commit for `gate` when the
/// combination needs a full gate, or when the gate is already bound to one. The
/// returned flag says whether it was stored.
///
/// The gate's mirror keeps it under the SHA-keyed ref that every job-branch
/// candidate has there; the project repository gets [`combined_ref`]. A refusal
/// stores nothing.
pub fn verify_and_materialize_stage_combination(
    repo_dir: &Path,
    target: &DeliveryTarget,
    candidates: &[StageTicketCandidate],
    gate: &CombinationGate,
) -> Verified<(StageCombinationResult, bool)> {
    let (result, scratch) = combine(repo_dir, target, candidates)?;
    if !result.requires_full_gate_on_combined_sha && !gate.is_bound {
        return Ok((result, false));
    }
    if !gate.is_job_branch {
        return Err(refused(
            "Only a job-branch gate can deliver a combination; name the gate of the job branch",
        ));
    }
    let head = result.combined_head_sha.as_str();
    let on_target = target
        .expected_tips()
        .iter()
        .any(|(branch, sha)| *branch == gate.base_branch && *sha == gate.base_sha);
    if !on_target || !scratch.is_ancestor(&gate.base_sha, head)? {
        return Err(StructuredFailureReceipt {
            expected_sha: Some(gate.base_sha.clone()),
            ..refused(format!(
                "The gate was opened on another commit of {}; open a new gate on the current one",
                gate.base_branch
            ))
        });
    }
    scratch.export(&gate.mirror, head, &format!("refs/polyclave-job/{head}"))?;
    scratch.export(repo_dir, head, &combined_ref(&gate.gate_id))?;
    Ok((result, true))
}

/// Whether `sha` names a commit of `repo`. A target "moved" from a commit that
/// never existed is a mistyped request.
pub(crate) fn has_commit(repo: &Path, sha: &str) -> bool {
    resolve_cli_binary(Path::new("git")).is_ok_and(|git| {
        local_git(&git, repo)
            .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
            .output()
            .is_ok_and(|out| out.status.success())
    })
}

/// The scratch repository still holds the combined commit as its `HEAD`.
fn combine(
    repo_dir: &Path,
    target: &DeliveryTarget,
    candidates: &[StageTicketCandidate],
) -> Verified<(StageCombinationResult, Scratch)> {
    validate_input(target, candidates)?;
    let git = resolve_cli_binary(Path::new("git"))
        .map_err(|_| host_failure("Git is not available on this host"))?;
    check_target(&git, repo_dir, target)?;

    let scratch = Scratch::create(&git, repo_dir)?;
    let start = target.integration_base();
    scratch.checkout(start)?;

    let mut tip = start.to_owned();
    let mut all_fast_forward = true;
    for candidate in candidates {
        let (new_tip, fast_forward) = scratch.integrate(&tip, candidate)?;
        tip = new_tip;
        all_fast_forward &= fast_forward;
    }
    let combined_tree_sha = scratch.verify_clean_tree(&tip)?;

    // The target may have moved while the combination was being built.
    check_target(&git, repo_dir, target)?;

    let result = StageCombinationResult {
        target: target.clone(),
        combined_head_sha: tip,
        combined_tree_sha,
        integrated_tickets: candidates.iter().map(|c| c.ticket_id.clone()).collect(),
        requires_full_gate_on_combined_sha: matches!(target, DeliveryTarget::StageBranch { .. })
            || candidates.len() > 1
            || !all_fast_forward,
    };
    Ok((result, scratch))
}

fn validate_input(target: &DeliveryTarget, candidates: &[StageTicketCandidate]) -> Verified<()> {
    for (branch, sha) in target.expected_tips() {
        if !valid_branch_name(branch) {
            return Err(refused("The target branch name is invalid"));
        }
        if !is_full_oid(sha) {
            return Err(refused(format!(
                "The expected SHA of {branch} is not a full commit SHA"
            )));
        }
    }
    if let DeliveryTarget::StageBranch {
        stage_branch,
        base_main,
        ..
    } = target
    {
        if stage_branch == base_main {
            return Err(refused("The stage branch and the main branch are the same"));
        }
    }
    if candidates.is_empty() {
        return Err(refused("There are no ticket candidates to integrate"));
    }
    let mut seen = HashSet::new();
    for candidate in candidates {
        if candidate.ticket_id.trim().is_empty() {
            return Err(refused("A candidate has no ticket ID"));
        }
        if !seen.insert(candidate.ticket_id.as_str()) {
            return Err(refused_ticket(candidate, "is listed more than once"));
        }
        if !is_full_oid(&candidate.base_sha) || !is_full_oid(&candidate.head_sha) {
            return Err(refused_ticket(
                candidate,
                "does not name full base and head commit SHAs",
            ));
        }
    }
    Ok(())
}

/// The commit a branch of `repo` is on now. `None` when it does not exist.
fn read_tip(git: &Path, repo: &Path, branch: &str) -> Verified<Option<String>> {
    let mut cmd = local_git(git, repo);
    cmd.args([
        "show-ref",
        "--verify",
        "--hash",
        &format!("refs/heads/{branch}"),
    ]);
    let tip = output(&mut cmd, "read the target branch")?;
    Ok(tip
        .status
        .success()
        .then(|| String::from_utf8_lossy(&tip.stdout).trim_end().to_owned()))
}

/// Like [`read_tip`]. A host that cannot run git also gives `None`.
pub(crate) fn branch_tip(repo: &Path, branch: &str) -> Option<String> {
    let git = resolve_cli_binary(Path::new("git")).ok()?;
    read_tip(&git, repo, branch).ok().flatten()
}

/// Refuse unless every target branch is still at its expected tip.
fn check_target(git: &Path, repo: &Path, target: &DeliveryTarget) -> Verified<()> {
    for (branch, expected) in target.expected_tips() {
        let observed = read_tip(git, repo, branch)?;
        if observed.as_deref() != Some(expected) {
            let summary = match &observed {
                Some(_) => format!("{branch} moved from its expected commit"),
                None => format!("{branch} does not exist"),
            };
            return Err(StructuredFailureReceipt {
                expected_sha: Some(expected.to_owned()),
                observed_sha: observed,
                evidence_refs: vec![format!("refs/heads/{branch}")],
                ..receipt(
                    FailureCategory::TargetMoved,
                    summary,
                    "Read the current target tips, rebuild the candidates and verify again",
                )
            });
        }
    }
    Ok(())
}

/// A private repository and checkout, removed on drop.
struct Scratch {
    root: PathBuf,
    work: PathBuf,
    git: PathBuf,
}

impl Scratch {
    fn create(git: &Path, repo: &Path) -> Verified<Self> {
        let mut cmd = local_git(git, repo);
        cmd.args([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ]);
        let objects = stdout_text(&mut cmd, "locate the repository objects")?;
        if objects.is_empty() || objects.contains(['\n', '\r']) {
            return Err(host_failure("The repository object path is not usable"));
        }

        let root = private_scratch_root()
            .map_err(|_| host_failure("Could not create a private scratch directory"))?;
        // Owned from here on, so every early return removes the directory.
        let scratch = Self {
            work: root.join("work"),
            git: git.to_owned(),
            root,
        };
        let mut init = local_git(git, &scratch.root);
        init.args([
            "init",
            "-q",
            "--template=",
            "--initial-branch=scratch",
            "work",
        ]);
        run(&mut init, "create the scratch repository")?;

        let git_dir = scratch.work.join(".git");
        let write = |relative: &str, content: &str| -> io::Result<()> {
            let path = git_dir.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, content)
        };
        write("objects/info/alternates", &format!("{objects}\n"))
            .and_then(|()| write("info/attributes", SCRATCH_ATTRIBUTES))
            .and_then(|()| write("info/no-user-attributes", ""))
            .map_err(|_| host_failure("Could not prepare the scratch repository"))?;
        Ok(scratch)
    }

    fn git(&self) -> Command {
        let mut cmd = local_git(&self.git, &self.work);
        // A user's own attributes file must not change how files merge.
        let mut attributes = std::ffi::OsString::from("core.attributesFile=");
        attributes.push(self.work.join(".git/info/no-user-attributes"));
        cmd.arg("-c").arg(attributes).args([
            "-c",
            "core.longpaths=true",
            "-c",
            "core.autocrlf=false",
            // No background process may outlive the call and race the cleanup.
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
        ]);
        cmd
    }

    fn checkout(&self, sha: &str) -> Verified<()> {
        let mut cmd = self.git();
        cmd.args(["checkout", "-q", "--detach", sha, "--"]);
        run(&mut cmd, "check out the integration base").map(|_| ())
    }

    fn is_commit(&self, sha: &str) -> Verified<bool> {
        let mut cmd = self.git();
        cmd.args(["cat-file", "-t", sha]);
        let out = output(&mut cmd, "read a candidate commit")?;
        Ok(out.status.success() && out.stdout.trim_ascii() == b"commit")
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Verified<bool> {
        let mut cmd = self.git();
        cmd.args(["merge-base", "--is-ancestor", ancestor, descendant]);
        match output(&mut cmd, "compare commits")?.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(host_failure("Local git could not compare commits")),
        }
    }

    /// Returns the new tip and whether it was a fast-forward.
    fn integrate(&self, tip: &str, candidate: &StageTicketCandidate) -> Verified<(String, bool)> {
        let (base, head) = (candidate.base_sha.as_str(), candidate.head_sha.as_str());
        if !self.is_commit(base)? || !self.is_commit(head)? {
            return Err(refused_ticket(
                candidate,
                "names a base or head commit that is not in the repository",
            ));
        }
        if base == head {
            return Err(refused_ticket(candidate, "contains no commits"));
        }
        if !self.is_ancestor(base, head)? {
            return Err(refused_ticket(
                candidate,
                "has a head that does not descend from its base",
            ));
        }
        if self.is_ancestor(head, tip)? {
            return Err(refused_ticket(
                candidate,
                "is already contained in the target",
            ));
        }
        // A fast-forward brings in `tip..head`. That is only the declared work
        // when the declared base is already part of the tip.
        if self.is_ancestor(base, tip)? && self.is_ancestor(tip, head)? {
            self.checkout(head)?;
            return Ok((head.to_owned(), true));
        }
        self.cherry_pick(candidate)?;
        Ok((self.rev_parse("HEAD")?, false))
    }

    fn cherry_pick(&self, candidate: &StageTicketCandidate) -> Verified<()> {
        let range = format!("{}..{}", candidate.base_sha, candidate.head_sha);
        let mut cmd = self.git();
        cmd.args([
            "rev-list",
            "--reverse",
            "--topo-order",
            "--format=%ct %P",
            &range,
        ]);
        let listing = stdout_text(&mut cmd, "list the candidate commits")?;
        // Two lines per commit: `commit <sha>`, then the format above.
        let mut commits = Vec::new();
        let mut lines = listing.lines();
        while let (Some(header), Some(detail)) = (lines.next(), lines.next()) {
            let mut fields = detail.split_whitespace();
            let (Some(sha), Some(time)) = (header.strip_prefix("commit "), fields.next()) else {
                return Err(host_failure("Local git returned an unexpected commit list"));
            };
            if fields.count() > 1 {
                return Err(refused_ticket(
                    candidate,
                    "contains a merge commit and cannot be fast-forwarded",
                ));
            }
            commits.push((sha, time));
        }

        for (sha, time) in commits {
            let mut cmd = self.git();
            // The author is kept from the original commit. A fixed committer
            // and the original commit time make the new SHA reproducible.
            cmd.env("GIT_COMMITTER_NAME", COMMITTER_NAME)
                .env("GIT_COMMITTER_EMAIL", COMMITTER_EMAIL)
                .env("GIT_COMMITTER_DATE", format!("@{time} +0000"))
                .args([
                    "cherry-pick",
                    "--allow-empty",
                    "--allow-empty-message",
                    "--keep-redundant-commits",
                    sha,
                ]);
            if output(&mut cmd, "apply a candidate commit")?
                .status
                .success()
            {
                continue;
            }
            let conflicts = self.unmerged_paths()?;
            let mut abort = self.git();
            abort.args(["cherry-pick", "--abort"]);
            // The scratch is discarded either way, so a failed abort is harmless.
            let _ = abort.output();
            if conflicts.is_empty() {
                return Err(host_failure(format!(
                    "Local git could not apply ticket {}",
                    candidate.ticket_id
                )));
            }
            return Err(StructuredFailureReceipt {
                affected_paths: conflicts,
                evidence_refs: vec![
                    format!("ticket:{}", candidate.ticket_id),
                    format!("commit:{sha}"),
                ],
                ..receipt(
                    FailureCategory::MergeConflict,
                    format!(
                        "Ticket {} conflicts with the work already on the target",
                        candidate.ticket_id
                    ),
                    "Rework the ticket on top of the work it conflicts with, then verify again",
                )
            });
        }
        Ok(())
    }

    /// Copies the combined commit into `dest` under `full_ref`, over a file
    /// path. Project hooks do not run and no other ref changes.
    fn export(&self, dest: &Path, sha: &str, full_ref: &str) -> Verified<()> {
        let no_hooks = self.root.join("no-hooks");
        fs::create_dir_all(&no_hooks)
            .map_err(|_| host_failure("Could not prepare the scratch repository"))?;
        let mut hooks = std::ffi::OsString::from("core.hooksPath=");
        hooks.push(&no_hooks);
        let mut fetch = local_git(&self.git, dest);
        fetch
            .arg("-c")
            .arg(hooks)
            .args([
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
                "fetch",
                "-q",
                "--no-tags",
                "--no-prune",
                "--no-write-fetch-head",
                "--no-recurse-submodules",
            ])
            .arg(&self.work)
            .arg(format!("+HEAD:{full_ref}"));
        run(&mut fetch, "store the combined commit")?;
        let mut stored = local_git(&self.git, dest);
        stored.args(["rev-parse", "--verify", full_ref]);
        if stdout_text(&mut stored, "read back the combined commit")? != sha {
            return Err(host_failure(
                "The stored combined commit is not the verified one",
            ));
        }
        Ok(())
    }

    fn unmerged_paths(&self) -> Verified<Vec<String>> {
        let mut cmd = self.git();
        cmd.args(["ls-files", "--unmerged", "-z"]);
        let out = run(&mut cmd, "list conflicted files")?;
        // `<mode> <oid> <stage>\t<path>`, one record per conflict stage.
        let paths: BTreeSet<String> = out
            .stdout
            .split(|b| *b == 0)
            .filter_map(|record| {
                let tab = record.iter().position(|b| *b == b'\t')?;
                Some(String::from_utf8_lossy(&record[tab + 1..]).into_owned())
            })
            .collect();
        Ok(paths.into_iter().collect())
    }

    fn rev_parse(&self, revision: &str) -> Verified<String> {
        let mut cmd = self.git();
        cmd.args(["rev-parse", "--verify", revision]);
        let sha = stdout_text(&mut cmd, "resolve the combined commit")?;
        if !is_full_oid(&sha) {
            return Err(host_failure("Local git returned an unexpected commit SHA"));
        }
        Ok(sha)
    }

    /// Returns the tree of `head` after checking that HEAD, index and files
    /// all match it.
    fn verify_clean_tree(&self, head: &str) -> Verified<String> {
        let tree = self.rev_parse("HEAD^{tree}")?;
        let mut write_tree = self.git();
        write_tree.arg("write-tree");
        let index_tree = stdout_text(&mut write_tree, "read the combined index")?;
        let mut status = self.git();
        status.args(["status", "--porcelain=v1", "-z", "--untracked-files=all"]);
        let changes = run(&mut status, "check the combined tree")?.stdout;
        if self.rev_parse("HEAD")? != head || index_tree != tree || !changes.is_empty() {
            return Err(host_failure("The combined tree is not clean"));
        }
        Ok(tree)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        #[cfg(windows)]
        clear_readonly_objects(&self.work.join(".git/objects"));
        let _ = polyclave_os::remove_tree(&self.root, &mut 0);
    }
}

// Git writes read-only loose objects. Only visit the scratch object store,
// never the source repository named in info/alternates.
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_objects(dir: &Path) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            continue;
        }
        if meta.is_dir() {
            clear_readonly_objects(&entry.path());
        } else if meta.is_file() && meta.permissions().readonly() {
            let mut permissions = meta.permissions();
            permissions.set_readonly(false);
            let _ = fs::set_permissions(entry.path(), permissions);
        }
    }
}

fn private_scratch_root() -> io::Result<PathBuf> {
    let parent = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for _ in 0..SCRATCH_DIR_ATTEMPTS {
        let n = SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!("polyclave-stage-{pid}-{nanos}-{n}"));
        match polyclave_os::create_private_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Git with the user's configuration, replacement refs and network removed.
fn local_git(git: &Path, dir: &Path) -> Command {
    let mut cmd = clean_git(git, dir);
    cmd.env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_ATTR_NOSYSTEM", "1");
    cmd
}

fn output(cmd: &mut Command, action: &str) -> Verified<Output> {
    cmd.output()
        .map_err(|_| host_failure(format!("Local git could not {action}")))
}

fn run(cmd: &mut Command, action: &str) -> Verified<Output> {
    let out = output(cmd, action)?;
    if !out.status.success() {
        return Err(host_failure(format!("Local git could not {action}")));
    }
    Ok(out)
}

/// Standard output without its final line ending.
fn stdout_text(cmd: &mut Command, action: &str) -> Verified<String> {
    let text = String::from_utf8(run(cmd, action)?.stdout)
        .map_err(|_| host_failure(format!("Local git could not {action}")))?;
    Ok(text.trim_end_matches(['\n', '\r']).to_owned())
}

pub(crate) fn receipt(
    category: FailureCategory,
    summary: impl Into<String>,
    next_action: &str,
) -> StructuredFailureReceipt {
    StructuredFailureReceipt {
        category,
        tier: ProtectedActionTier::Ordinary,
        summary: summary.into(),
        affected_paths: Vec::new(),
        expected_sha: None,
        observed_sha: None,
        recoverable: true,
        next_action: next_action.to_owned(),
        evidence_refs: Vec::new(),
        recorded_at: utc_timestamp(SystemTime::now()),
    }
}

fn host_failure(summary: impl Into<String>) -> StructuredFailureReceipt {
    receipt(
        FailureCategory::HostCheckFailed,
        summary,
        "Check the local repository and disk space, then verify again",
    )
}

fn refused(summary: impl Into<String>) -> StructuredFailureReceipt {
    receipt(
        FailureCategory::PolicyRefused,
        summary,
        "Correct the delivery request, then verify again",
    )
}

fn refused_ticket(candidate: &StageTicketCandidate, problem: &str) -> StructuredFailureReceipt {
    StructuredFailureReceipt {
        evidence_refs: vec![format!("ticket:{}", candidate.ticket_id)],
        ..refused(format!("Ticket {} {problem}", candidate.ticket_id))
    }
}

/// Same format as the store's timestamps: `YYYY-MM-DDTHH:MM:SS.mmmZ`.
fn utc_timestamp(time: SystemTime) -> String {
    let elapsed = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = elapsed.as_secs();
    // Howard Hinnant's civil-from-days conversion (proleptic Gregorian).
    let z = secs / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        secs / 3_600 % 24,
        secs / 60 % 60,
        secs % 60,
        elapsed.subsec_millis()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn utc_timestamp_handles_epoch_leap_day_and_year_end() {
        for (millis, expected) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_400_123, "2000-02-29T00:00:00.123Z"),
            (1_735_689_599_999, "2024-12-31T23:59:59.999Z"),
        ] {
            assert_eq!(
                utc_timestamp(UNIX_EPOCH + Duration::from_millis(millis)),
                expected
            );
        }
    }
}
