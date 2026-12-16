use crate::{classify::BranchCheck, GitError};
use polyclave_os::{canonical_real_path, create_private_dir, resolve_cli_binary};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
};

type Result<T> = std::result::Result<T, GitError>;
type RepoLocks = HashMap<PathBuf, Arc<Mutex<()>>>;
type GitOutput = dyn Fn(Command) -> Result<Output> + Send + Sync;

/// A local delivery always refers to two named refs and one reviewed range.
#[derive(Clone, Copy)]
pub struct LocalMerge<'a> {
    pub base_branch: &'a str,
    pub job_branch: &'a str,
    pub expected_base_sha: &'a str,
    pub head_sha: &'a str,
}

pub struct MirrorManager {
    pub(crate) root: PathBuf,
    git: PathBuf,
    hooks: PathBuf,
    locks: Arc<Mutex<RepoLocks>>,
    output: Option<Box<GitOutput>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunGit {
    pub repo: PathBuf,
    pub mirror: PathBuf,
    pub id: String,
    pub base: String,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttemptGit {
    pub run: RunGit,
    pub number: u32,
}

impl AttemptGit {
    pub fn branch(&self) -> String {
        format!("agent/{}/a{}", self.run.id, self.number)
    }
    pub fn full_ref(&self) -> String {
        format!("refs/heads/{}", self.branch())
    }
    pub fn name(&self) -> String {
        format!("{}-a{}", self.run.id, self.number)
    }
}
impl RunGit {
    pub fn base_ref(&self) -> String {
        format!("refs/bases/{}", self.id)
    }
}

impl MirrorManager {
    pub fn new(root: &Path) -> Result<Self> {
        let root = canonical_real_path(root)?;
        for name in [
            "mirrors",
            "worktrees",
            "staging",
            "empty-hooks",
            "commit-stage",
        ] {
            private_subdir(&root.join(name))?;
        }
        Ok(Self {
            git: resolve_cli_binary(Path::new("git"))?,
            hooks: root.join("empty-hooks"),
            root,
            locks: Arc::default(),
            output: None,
        })
    }

    pub(crate) fn with_git_output(
        &self,
        output: impl Fn(Command) -> Result<Output> + Send + Sync + 'static,
    ) -> Self {
        Self {
            root: self.root.clone(),
            git: self.git.clone(),
            hooks: self.hooks.clone(),
            locks: self.locks.clone(),
            output: Some(Box::new(output)),
        }
    }

    pub(crate) fn with_repo<T>(
        &self,
        repo: &Path,
        job: impl FnOnce(&Path) -> Result<T>,
    ) -> Result<T> {
        let repo = canonical_real_path(repo)?;
        let lock = self
            .locks
            .lock()
            .map_err(|_| GitError::Invalid("repository locks unavailable"))?
            .entry(repo.clone())
            .or_default()
            .clone();
        let _guard = lock
            .lock()
            .map_err(|_| GitError::Invalid("repository lock unavailable"))?;
        job(&repo)
    }

    fn base_git_command(&self, dir: &Path, isolate_config: bool) -> Command {
        let mut cmd = Command::new(&self.git);
        for (key, _) in std::env::vars_os() {
            let upper = key.to_string_lossy().to_ascii_uppercase();
            if upper.starts_with("GIT_")
                && (isolate_config
                    || !matches!(
                        upper.as_str(),
                        "GIT_CONFIG_GLOBAL" | "GIT_CONFIG_SYSTEM" | "GIT_CONFIG_NOSYSTEM"
                    ))
            {
                cmd.env_remove(key);
            }
        }
        if isolate_config {
            cmd.env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "");
        }
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .arg("-C")
            .arg(dir)
            .arg("-c")
            .arg(format!("core.hooksPath={}", self.hooks.display()));
        cmd
    }

    pub(crate) fn git<I, S>(&self, dir: &Path, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.base_git_command(dir, true);
        cmd.args(args);
        match &self.output {
            Some(output) => output(cmd),
            None => Ok(cmd.output()?),
        }
    }

    fn worktree_line_ending_args(&self, wt_path: &Path) -> Vec<String> {
        let read = |key: &str| -> Option<String> {
            let mut cmd = self.base_git_command(wt_path, false);
            cmd.args(["config", "--get", key]);
            let out = match &self.output {
                Some(output) => output(cmd).ok()?,
                None => cmd.output().ok()?,
            };
            out.status.success().then(|| {
                String::from_utf8_lossy(&out.stdout)
                    .trim()
                    .to_ascii_lowercase()
            })
        };
        let mut args = Vec::new();
        if let Some(raw) = read("core.autocrlf") {
            let normalized = match raw.as_str() {
                "true" | "yes" | "on" | "1" => Some("true"),
                "false" | "no" | "off" | "0" => Some("false"),
                "input" => Some("input"),
                _ => None,
            };
            if let Some(val) = normalized {
                args.push("-c".to_owned());
                args.push(format!("core.autocrlf={val}"));
            }
        }
        if let Some(raw) = read("core.eol") {
            let normalized = match raw.as_str() {
                "lf" => Some("lf"),
                "crlf" => Some("crlf"),
                "native" => Some("native"),
                _ => None,
            };
            if let Some(val) = normalized {
                args.push("-c".to_owned());
                args.push(format!("core.eol={val}"));
            }
        }
        args
    }

    pub(crate) fn require<I, S>(&self, dir: &Path, args: I, op: &'static str) -> Result<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let out = self.git(dir, args)?;
        if !out.status.success() {
            return Err(GitError::Command(op));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
    }

    pub fn mirror_path(&self, repo: &Path) -> PathBuf {
        let key = format!("{:x}", Sha256::digest(repo.as_os_str().as_encoded_bytes()));
        self.root
            .join("mirrors")
            .join(format!("{}.git", &key[..16]))
    }

    /// Reads the repository's `origin` once, for the PR gate's post-R1 publish
    /// step only. Admission, the mirror and R1 never use it, and a missing or
    /// unreadable origin never blocks admission: it yields an empty snapshot,
    /// which the gate later refuses to publish from. Credentials embedded in a
    /// URL are removed before the snapshot leaves this function.
    pub fn origin_snapshot(&self, repo: &Path) -> polyclave_store::OriginSnapshot {
        let read = |key: &str| -> Vec<String> {
            match self.git(repo, ["config", "--local", "--get-all", key]) {
                Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(strip_url_credentials)
                    .collect(),
                _ => Vec::new(),
            }
        };
        polyclave_store::OriginSnapshot {
            urls: read("remote.origin.url"),
            push_urls: read("remote.origin.pushurl"),
        }
    }

    pub fn admit(&self, repo: &Path, id: &str, base_branch: &str) -> Result<RunGit> {
        validate_id(id)?;
        self.with_repo(repo, |repo| {
            // Ignore origin entirely: this reads a local refs/heads name.
            let branch = format!("refs/heads/{base_branch}");
            self.require(
                repo,
                ["check-ref-format", branch.as_str()],
                "invalid base branch",
            )?;
            let base = self.oid(repo, &format!("{branch}^{{commit}}"))?;
            let mirror = self.mirror_path(repo);
            if !mirror.exists() {
                create_private_dir(&mirror)?;
                self.require(
                    &mirror,
                    ["init", "--bare", "--template="],
                    "init host mirror",
                )?;
            }
            ensure_real(&mirror)?;
            if self.require(
                &mirror,
                ["rev-parse", "--is-bare-repository"],
                "inspect host mirror",
            )? != "true"
            {
                return Err(GitError::Invalid("host mirror must be bare"));
            }
            for key in ["receive.denyDeletes", "receive.denyNonFastForwards"] {
                self.require(
                    &mirror,
                    ["config", "--local", key, "true"],
                    "set mirror policy",
                )?;
            }
            let run = RunGit {
                repo: repo.to_path_buf(),
                mirror,
                id: id.to_owned(),
                base,
            };
            match self.ref_tip(&run.mirror, &run.base_ref())? {
                Some(existing) if existing == run.base => (),
                Some(_) => return Err(GitError::Invalid("an immutable base already exists")),
                None => self.fetch(
                    &run.mirror,
                    repo,
                    &format!("{}:{}", run.base, run.base_ref()),
                )?,
            }
            self.validate_run(&run, repo)?;
            Ok(run)
        })
    }

    pub(crate) fn validate_run(&self, run: &RunGit, repo: &Path) -> Result<()> {
        validate_id(&run.id)?;
        validate_oid(&run.base)?;
        if run.repo != repo || run.mirror != self.mirror_path(repo) {
            return Err(GitError::Invalid("run does not name its host-owned mirror"));
        }
        ensure_real(&run.mirror)?;
        if self.ref_tip(&run.mirror, &run.base_ref())?.as_deref() != Some(&run.base) {
            return Err(GitError::Invalid(
                "mirror baseline differs from the stored SHA",
            ));
        }
        Ok(())
    }

    pub(crate) fn fetch(&self, to: &Path, from: &Path, spec: &str) -> Result<()> {
        let mut args: Vec<OsString> = [
            "fetch",
            "--atomic",
            "--no-tags",
            "--no-prune",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            "--upload-pack=git-upload-pack",
            "--",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        args.extend([from.as_os_str().to_owned(), spec.into()]);
        self.require(to, args, "fetch local exact ref")?;
        Ok(())
    }

    pub(crate) fn oid(&self, dir: &Path, rev: &str) -> Result<String> {
        let sha = self.require(
            dir,
            ["rev-parse", "--verify", "--end-of-options", rev],
            "read commit",
        )?;
        validate_oid(&sha)?;
        Ok(sha)
    }

    fn ref_tip(&self, repo: &Path, name: &str) -> Result<Option<String>> {
        let out = self.git(repo, ["show-ref", "--verify", "--hash", "--", name])?;
        if out.status.success() {
            let tip = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            validate_oid(&tip)?;
            return Ok(Some(tip));
        }
        // show-ref -q verifies the identity but does not dereference a bad object.
        let exists = self.git(repo, ["for-each-ref", "--format=%(refname)", name])?;
        if exists.status.success()
            && !String::from_utf8_lossy(&exists.stdout)
                .lines()
                .any(|l| l == name)
        {
            return Ok(None);
        }
        Err(GitError::Command("read mirror ref"))
    }

    pub(crate) fn staging_ref(&self, staging: &Path, name: &str) -> Result<Option<String>> {
        // ls-remote uses Git's upload-pack boundary; never execute general
        // repository commands against Worker-writable .git configuration.
        let out = self.git(
            &self.root,
            [
                OsStr::new("ls-remote"),
                OsStr::new("--exit-code"),
                OsStr::new("--refs"),
                OsStr::new("--upload-pack=git-upload-pack"),
                OsStr::new("--"),
                staging.as_os_str(),
                OsStr::new(name),
            ],
        )?;
        match out.status.code() {
            Some(0) => {
                let s = String::from_utf8_lossy(&out.stdout);
                let (oid, reference) = s
                    .trim_end()
                    .split_once('\t')
                    .ok_or(GitError::Invalid("invalid staging ref"))?;
                if reference != name {
                    return Err(GitError::Invalid("unexpected staging ref"));
                }
                validate_oid(oid)?;
                Ok(Some(oid.to_owned()))
            }
            Some(2) => Ok(None),
            _ => Err(GitError::Command("read staging ref")),
        }
    }

    /// Must run for submit, exit and Recovery (even without a receipt).
    pub fn reconcile(&self, a: &AttemptGit) -> BranchCheck {
        let staged = self.with_repo(&a.run.repo, |repo| {
            self.validate_run(&a.run, repo)?;
            validate_attempt(a)?;
            let stage = self.staging_path(a);
            ensure_real(&stage)?;
            let reference = a.full_ref();
            if let Some(staged) = self.staging_ref(&stage, &reference)? {
                let published = self.ref_tip(&a.run.mirror, &reference)?;
                if published.as_deref() != Some(&staged) {
                    let spec = format!("{reference}:{reference}");
                    self.fetch(&a.run.mirror, &stage, &spec)?;
                    if self.ref_tip(&a.run.mirror, &reference)?.as_deref() != Some(&staged) {
                        return Err(GitError::Invalid("staging moved during transfer"));
                    }
                }
            }
            self.check_under_lock(a)
        });
        if let Ok(check) = staged {
            return check;
        }
        self.with_repo(&a.run.repo, |repo| {
            self.validate_run(&a.run, repo)?;
            validate_attempt(a)?;
            if self.ref_tip(&a.run.mirror, &a.full_ref())?.is_some() {
                self.check_under_lock(a)
            } else {
                Ok(BranchCheck::Unreadable)
            }
        })
        .unwrap_or(BranchCheck::Unreadable)
    }

    pub fn check_run_branch(&self, a: &AttemptGit) -> BranchCheck {
        self.with_repo(&a.run.repo, |repo| {
            self.validate_run(&a.run, repo)?;
            validate_attempt(a)?;
            self.check_under_lock(a)
        })
        .unwrap_or(BranchCheck::Unreadable)
    }

    fn check_under_lock(&self, a: &AttemptGit) -> Result<BranchCheck> {
        let Some(tip) = self.ref_tip(&a.run.mirror, &a.full_ref())? else {
            return Ok(BranchCheck::Absent);
        };
        let problem = self.branch_problem(a, &tip)?;
        Ok(BranchCheck::Present { tip, problem })
    }

    pub(crate) fn branch_problem(&self, a: &AttemptGit, tip: &str) -> Result<Option<String>> {
        let mirror = &a.run.mirror;
        let base = &a.run.base;
        if tip == base {
            return Ok(Some("commit range is empty".into()));
        }
        let is_ancestor = self.git(mirror, ["merge-base", "--is-ancestor", base, tip])?;
        match is_ancestor.status.code() {
            Some(0) => (),
            Some(1) => return Ok(Some("immutable base is not an ancestor".into())),
            _ => return Err(GitError::Command("verify base ancestry")),
        }
        let rev = format!("{base}..{tip}");
        let all = self.require(mirror, ["rev-list", &rev], "enumerate commit range")?;
        if all.is_empty() {
            return Ok(Some("commit range is empty".into()));
        }
        for oid in all.lines() {
            validate_oid(oid)?;
            let trailers = self.require(
                mirror,
                [
                    "show",
                    "-s",
                    "--format=%(trailers:key=Run-Id,valueonly,unfold)",
                    "--no-notes",
                    oid,
                ],
                "read Run-Id trailers",
            )?;
            if !trailers.lines().any(|t| t.trim() == a.run.id) {
                return Ok(Some(format!("commit {oid} is missing its Run-Id trailer")));
            }
        }
        Ok(None)
    }

    pub fn commit_summary(&self, a: &AttemptGit, tip: &str) -> Result<CommitSummary> {
        self.with_repo(&a.run.repo, |repo| {
            self.validate_run(&a.run, repo)?;
            validate_oid(tip)?;
            let range = format!("{}..{tip}", a.run.base);
            let files = self.require(
                &a.run.mirror,
                [
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--numstat",
                    &range,
                    "--",
                ],
                "summarize files",
            )?;
            let commits = self.require(
                &a.run.mirror,
                ["log", "--format=%H%x09%s", &range, "--"],
                "summarize commits",
            )?;
            Ok(CommitSummary { files, commits })
        })
    }

    /// Called after the terminal state is already committed. Errors are retryable
    /// synchronization warnings and cannot alter the result.
    pub fn sync_done(&self, a: &AttemptGit, result: &str) -> Result<()> {
        self.with_repo(&a.run.repo, |repo| {
            self.validate_run(&a.run, repo)?;
            validate_attempt(a)?;
            validate_oid(result)?;
            let r = a.full_ref();
            if self.ref_tip(&a.run.mirror, &r)?.as_deref() != Some(result) {
                return Err(GitError::Invalid("mirror tip changed since the result"));
            }
            let dest = format!("refs/heads/polyclave/{}", a.run.id);
            self.fetch(repo, &a.run.mirror, &format!("{r}:{dest}"))?;
            if self.ref_tip(repo, &dest)?.as_deref() != Some(result) {
                return Err(GitError::Invalid(
                    "local result ref differs from verified tip",
                ));
            }
            Ok(())
        })
    }

    /// Fast-forwards the user's `refs/heads/polyclave/<runId>` to `head`, a commit
    /// of the host mirror, for an approved local PR gate.
    ///
    /// The branch only ever moves forward: a branch whose tip is not an ancestor of
    /// `head` is refused and left as it is. Nothing else in the user's repository is
    /// touched — not the base branch, `HEAD`, the index or the working tree — because
    /// the only write is a non-forced fetch into that one ref.
    pub fn publish_result_branch(&self, run: &RunGit, head: &str) -> Result<PublishOutcome> {
        self.with_repo(&run.repo, |repo| {
            self.validate_run(run, repo)?;
            validate_oid(head)?;
            let commit = format!("{head}^{{commit}}");
            if self.oid(&run.mirror, &commit)? != head {
                return Err(GitError::Invalid("gate head is not a commit of the mirror"));
            }
            match self
                .git(&run.mirror, ["merge-base", "--is-ancestor", &run.base, head])?
                .status
                .code()
            {
                Some(0) => {}
                Some(1) => {
                    return Err(GitError::Invalid(
                        "gate head does not descend from the run baseline",
                    ))
                }
                _ => return Err(GitError::Command("verify gate head ancestry")),
            }
            let dest = format!("refs/heads/polyclave/{}", run.id);
            let current = self.ref_tip(repo, &dest)?;
            if current.as_deref() == Some(head) {
                return Ok(PublishOutcome::AlreadyAtHead);
            }
            if let Some(tip) = current.as_deref() {
                // A tip the mirror never held is the user's own commit: the branch
                // went its own way, so it is diverged, not a Git failure.
                let known = self
                    .git(&run.mirror, ["cat-file", "-e", &format!("{tip}^{{commit}}")])?
                    .status
                    .success();
                let ancestor = known
                    && match self
                        .git(&run.mirror, ["merge-base", "--is-ancestor", tip, head])?
                        .status
                        .code()
                    {
                        Some(0) => true,
                        Some(1) => false,
                        _ => return Err(GitError::Command("verify result branch ancestry")),
                    };
                if !ancestor {
                    return Err(GitError::Invalid(
                        "result branch has diverged from the gate head",
                    ));
                }
            }
            let checked_out = self.git(repo, ["symbolic-ref", "--quiet", "HEAD"])?;
            if String::from_utf8_lossy(&checked_out.stdout).trim() == dest {
                return Err(GitError::Invalid(
                    "the result branch is checked out in the repository; switch to another branch and approve again",
                ));
            }
            // A local fetch serves refs, not bare SHAs, so the head is exposed
            // under a host-only ref for the duration of the fetch.
            let staged = format!("refs/polyclave-publish/{}", run.id);
            self.require(
                &run.mirror,
                ["update-ref", "--no-deref", &staged, head],
                "stage result branch head",
            )?;
            let fetched = self.fetch(repo, &run.mirror, &format!("{staged}:{dest}"));
            let _ = self.git(&run.mirror, ["update-ref", "-d", &staged]);
            fetched?;
            if self.ref_tip(repo, &dest)?.as_deref() != Some(head) {
                return Err(GitError::Invalid(
                    "result branch differs from the gate head",
                ));
            }
            Ok(PublishOutcome::Moved)
        })
    }

    /// Resolves the repository's main/default branch host-side without trusting
    /// any caller-supplied branch name.
    pub fn resolve_repo_main_branch(&self, repo: &Path) -> Result<String> {
        self.with_repo(repo, |repo| {
            let origin_head = self.git(
                repo,
                ["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
            )?;
            if origin_head.status.success() {
                if let Some(name) = String::from_utf8_lossy(&origin_head.stdout)
                    .trim()
                    .strip_prefix("refs/remotes/origin/")
                {
                    if !name.is_empty()
                        && !name.starts_with("lead/")
                        && self.ref_tip(repo, &format!("refs/heads/{name}"))?.is_some()
                    {
                        return Ok(name.to_owned());
                    }
                }
            }
            for candidate in ["main", "master"] {
                if self
                    .ref_tip(repo, &format!("refs/heads/{candidate}"))?
                    .is_some()
                {
                    return Ok(candidate.to_owned());
                }
            }
            let head = self.git(repo, ["symbolic-ref", "--quiet", "HEAD"])?;
            if head.status.success() {
                if let Some(name) = String::from_utf8_lossy(&head.stdout)
                    .trim()
                    .strip_prefix("refs/heads/")
                {
                    if !name.is_empty() && !name.starts_with("lead/") {
                        return Ok(name.to_owned());
                    }
                }
            }
            Err(GitError::Invalid("could not determine project main branch"))
        })
    }

    /// Returns `(commit_sha, run_id_trailers)` for every commit in `base_sha..head_sha`.
    pub fn job_branch_range_commits(
        &self,
        repo: &Path,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<(String, Vec<String>)>> {
        validate_oid(base_sha)?;
        validate_oid(head_sha)?;
        self.with_repo(repo, |repo| {
            let range = format!("{base_sha}..{head_sha}");
            let out = self.require(
                repo,
                [
                    "log",
                    "--format=%H%x09%(trailers:key=Run-Id,valueonly,separator=,)",
                    &range,
                ],
                "list job branch commits",
            )?;
            let mut commits = Vec::new();
            for line in out.lines() {
                let line = line.trim_end();
                if line.is_empty() {
                    continue;
                }
                let (sha, trailers) = line.split_once('\t').unwrap_or((line, ""));
                let run_ids = trailers
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                commits.push((sha.trim().to_owned(), run_ids));
            }
            Ok(commits)
        })
    }

    /// Lists every commit SHA in `base_sha..head_sha` in chronological order (`--reverse`)
    /// after verifying `base_sha` is an ancestor of `head_sha`. Works on both checkouts
    /// and bare mirrors.
    pub fn commit_range_hashes_in_dir(
        dir: &Path,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<String>> {
        validate_oid(base_sha)?;
        validate_oid(head_sha)?;
        let mgr = MirrorManager {
            root: PathBuf::new(),
            git: resolve_cli_binary(Path::new("git"))?,
            hooks: PathBuf::new(),
            locks: Arc::default(),
            output: None,
        };
        let dir = canonical_real_path(dir)?;
        ensure_real(&dir)?;
        mgr.verify_is_ancestor(
            &dir,
            base_sha,
            head_sha,
            "job branch does not descend from base commit",
            "verify commit range ancestry",
        )?;
        let range = format!("{base_sha}..{head_sha}");
        let out = mgr.require(
            &dir,
            ["log", "--reverse", "--format=%H", &range],
            "list commit range",
        )?;
        Ok(out
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Resolves the current commit OID of `refs/heads/<branch>` in `repo`, if present.
    pub fn branch_tip_oid(repo: &Path, branch: &str) -> Result<Option<String>> {
        let mgr = MirrorManager {
            root: PathBuf::new(),
            git: resolve_cli_binary(Path::new("git"))?,
            hooks: PathBuf::new(),
            locks: Arc::default(),
            output: None,
        };
        let repo = canonical_real_path(repo)?;
        ensure_real(&repo)?;
        let full_ref = format!("refs/heads/{branch}");
        mgr.require(
            &repo,
            ["check-ref-format", &full_ref],
            "invalid branch name",
        )?;
        mgr.ref_tip(&repo, &full_ref)
    }

    /// Validates that `job_branch` has `lead/<job>` form and is a valid git branch name.
    pub fn validate_job_branch_name(&self, repo: &Path, job_branch: &str) -> Result<()> {
        let Some(job) = job_branch.strip_prefix("lead/") else {
            return Err(GitError::Invalid("job branch must start with lead/"));
        };
        if job.is_empty() || job.chars().any(char::is_whitespace) {
            return Err(GitError::Invalid("job branch must have lead/<job> form"));
        }
        self.with_repo(repo, |repo| {
            let full = format!("refs/heads/{job_branch}");
            self.require(
                repo,
                ["check-ref-format", full.as_str()],
                "invalid job branch",
            )?;
            Ok(())
        })
    }

    /// Resolves `base_branch` and `job_branch` in `repo`, validates `base_sha != head_sha`
    /// with `base_sha` an ancestor of `head_sha`, and ensures both commits are present
    /// in `mirror` under immutable SHA-keyed `refs/polyclave-job/<sha>` refs.
    pub fn resolve_job_branch_range(
        &self,
        repo: &Path,
        mirror: &Path,
        base_branch: &str,
        job_branch: &str,
    ) -> Result<(String, String)> {
        if !job_branch.starts_with("lead/") {
            return Err(GitError::Invalid("job branch must start with lead/"));
        }
        self.with_repo(repo, |repo| {
            ensure_real(mirror)?;
            let base_ref = format!("refs/heads/{base_branch}");
            let job_ref = format!("refs/heads/{job_branch}");
            self.require(
                repo,
                ["check-ref-format", base_ref.as_str()],
                "invalid base branch",
            )?;
            self.require(
                repo,
                ["check-ref-format", job_ref.as_str()],
                "invalid job branch",
            )?;
            let base_sha = self.oid(repo, &format!("{base_ref}^{{commit}}"))?;
            let head_sha = self.oid(repo, &format!("{job_ref}^{{commit}}"))?;
            if base_sha == head_sha {
                return Err(GitError::Invalid(
                    "job branch has no commits ahead of base branch",
                ));
            }
            match self
                .git(repo, ["merge-base", "--is-ancestor", &base_sha, &head_sha])?
                .status
                .code()
            {
                Some(0) => {}
                Some(1) => {
                    return Err(GitError::Invalid(
                        "job branch does not descend from base branch",
                    ))
                }
                _ => return Err(GitError::Command("verify job branch ancestry")),
            }
            for (src_ref, sha) in [(&base_ref, &base_sha), (&job_ref, &head_sha)] {
                let mirror_ref = format!("refs/polyclave-job/{sha}");
                if self.ref_tip(mirror, &mirror_ref)?.as_deref() != Some(sha.as_str()) {
                    self.fetch(mirror, repo, &format!("{src_ref}:{mirror_ref}"))?;
                    if self.ref_tip(mirror, &mirror_ref)?.as_deref() != Some(sha.as_str()) {
                        return Err(GitError::Invalid("job branch moved during mirror sync"));
                    }
                }
            }
            Ok((base_sha, head_sha))
        })
    }

    /// Fast-forwards `refs/heads/<job_branch>` in `repo` from `expected_tip` to
    /// `new_head` (a commit already present in `mirror`). Refuses non-fast-forward
    /// moves, branches that moved since `expected_tip`, and any checked-out branch
    /// with uncommitted changes.
    pub fn fast_forward_job_branch(
        &self,
        repo: &Path,
        mirror: &Path,
        job_branch: &str,
        expected_tip: &str,
        new_head: &str,
    ) -> Result<()> {
        self.with_repo(repo, |repo| {
            self.fast_forward_job_branch_inner(repo, mirror, job_branch, expected_tip, new_head)
        })
    }

    /// Standalone fast-forward helper for callers that hold the repository and
    /// mirror paths without a [`MirrorManager`] handle.
    pub fn fast_forward_job_branch_in_repo(
        repo: &Path,
        mirror: &Path,
        job_branch: &str,
        expected_tip: &str,
        new_head: &str,
    ) -> Result<()> {
        let mgr = MirrorManager {
            root: PathBuf::new(),
            git: resolve_cli_binary(Path::new("git"))?,
            hooks: PathBuf::new(),
            locks: Arc::default(),
            output: None,
        };
        let repo = canonical_real_path(repo)?;
        mgr.fast_forward_job_branch_inner(&repo, mirror, job_branch, expected_tip, new_head)
    }

    fn verify_is_ancestor(
        &self,
        dir: &Path,
        ancestor: &str,
        descendant: &str,
        not_ancestor_msg: &'static str,
        op: &'static str,
    ) -> Result<()> {
        match self
            .git(dir, ["merge-base", "--is-ancestor", ancestor, descendant])?
            .status
            .code()
        {
            Some(0) => Ok(()),
            Some(1) => Err(GitError::Invalid(not_ancestor_msg)),
            _ => Err(GitError::Command(op)),
        }
    }

    fn check_worktree_clean(
        &self,
        wt_path: &Path,
        line_ending_args: &[String],
        dirty_msg: &'static str,
    ) -> Result<()> {
        let mut args = line_ending_args.to_vec();
        args.extend(["status".to_owned(), "--porcelain".to_owned()]);
        let dirty = self.require(wt_path, args, "check worktree cleanliness")?;
        if !dirty.trim().is_empty() {
            return Err(GitError::Invalid(dirty_msg));
        }
        Ok(())
    }

    fn checked_out_clean_worktree(
        &self,
        repo: &Path,
        branch_ref: &str,
        dirty_msg: &'static str,
    ) -> Result<Option<PathBuf>> {
        let Some(wt_path) = self.checked_out_worktree_for_branch(repo, branch_ref)? else {
            return Ok(None);
        };
        let line_ending_args = self.worktree_line_ending_args(&wt_path);
        self.check_worktree_clean(&wt_path, &line_ending_args, dirty_msg)?;
        Ok(Some(wt_path))
    }

    fn stage_commit_into_repo(
        &self,
        repo: &Path,
        mirror: &Path,
        sha: &str,
        local_tmp: &str,
    ) -> Result<()> {
        let staged = format!("refs/polyclave-publish-job/{sha}");
        self.require(
            mirror,
            ["update-ref", "--no-deref", &staged, sha],
            "stage job branch head",
        )?;
        let fetched = self.fetch(repo, mirror, &format!("{staged}:{local_tmp}"));
        let _ = self.git(mirror, ["update-ref", "-d", &staged]);
        fetched
    }

    fn apply_fast_forward_ref(&self, target: FastForwardTarget<'_>) -> Result<()> {
        if let Some(wt_path) = target.checked_out_wt {
            let line_ending_args = self.worktree_line_ending_args(wt_path);
            self.check_worktree_clean(wt_path, &line_ending_args, target.msgs.dirty)?;
            if self.ref_tip(target.repo, target.dest_ref)?.as_deref()
                != Some(target.expected_old_sha)
            {
                return Err(GitError::Invalid(target.msgs.moved));
            }
            let mut merge_args = line_ending_args;
            merge_args.extend([
                "merge".to_owned(),
                "--ff-only".to_owned(),
                target.local_tmp.to_owned(),
            ]);
            let merged = self.git(wt_path, merge_args)?;
            if !merged.status.success() {
                return Err(GitError::Invalid(target.msgs.merge_failed));
            }
        } else {
            let updated = self.git(
                target.repo,
                [
                    "update-ref",
                    "--no-deref",
                    target.dest_ref,
                    target.new_head,
                    target.expected_old_sha,
                ],
            )?;
            if !updated.status.success() {
                return Err(GitError::Invalid(target.msgs.cas_failed));
            }
        }
        if self.ref_tip(target.repo, target.dest_ref)?.as_deref() != Some(target.new_head) {
            return Err(GitError::Invalid(target.msgs.mismatch));
        }
        Ok(())
    }

    /// Merges an approved `local_only` job branch into `base_branch` (typically `main`)
    /// in `repo` by fast-forward only, advancing `job_branch` to `head_sha` if needed.
    ///
    /// Never pushes, never force-updates, never creates a merge commit, and never
    /// discards uncommitted changes in any checked-out worktree.
    pub fn merge_local_job_branch(
        &self,
        repo: &Path,
        mirror: &Path,
        base_branch: &str,
        job_branch: &str,
        expected_base_sha: &str,
        head_sha: &str,
    ) -> Result<()> {
        self.merge_local_job_branch_guarded(
            repo,
            mirror,
            LocalMerge {
                base_branch,
                job_branch,
                expected_base_sha,
                head_sha,
            },
            |_| Ok(()),
        )
    }

    /// Reconciliation is read-only. Both retained tips must have reached the
    /// approved commit. A partial advance or an ambiguous checkout is not proof.
    pub fn verify_local_job_delivery(
        &self,
        repo: &Path,
        range: LocalMerge<'_>,
        old_job: &str,
    ) -> Result<()> {
        self.with_repo(repo, |repo| {
            for old in [range.expected_base_sha, old_job] {
                validate_oid(old)?;
                validate_oid(range.head_sha)?;
                self.verify_is_ancestor(
                    repo,
                    old,
                    range.head_sha,
                    "delivery ancestry changed",
                    "verify local delivery",
                )?;
            }
            for branch in [range.job_branch, range.base_branch] {
                let name = format!("refs/heads/{branch}");
                if self.ref_tip(repo, &name)?.as_deref() != Some(range.head_sha) {
                    return Err(GitError::Invalid(
                        "local delivery is incomplete or refs have moved",
                    ));
                }
                self.checked_out_clean_worktree(repo, &name, "delivery checkout is dirty")?;
            }
            Ok(())
        })
    }

    /// The host callback durably binds the observed previous job tip to
    /// the approval before the first change to either delivery ref.
    pub fn merge_local_job_branch_guarded(
        &self,
        repo: &Path,
        mirror: &Path,
        range: LocalMerge<'_>,
        before_apply: impl FnOnce(Option<&str>) -> Result<()>,
    ) -> Result<()> {
        self.with_repo(repo, |repo| {
            self.merge_local_job_branch_inner(repo, mirror, range, before_apply)
        })
    }

    fn merge_local_job_branch_inner(
        &self,
        repo: &Path,
        mirror: &Path,
        range: LocalMerge<'_>,
        before_apply: impl FnOnce(Option<&str>) -> Result<()>,
    ) -> Result<()> {
        let LocalMerge {
            base_branch,
            job_branch,
            expected_base_sha,
            head_sha,
        } = range;
        if !job_branch.starts_with("lead/") {
            return Err(GitError::Invalid("job branch must start with lead/"));
        }
        if base_branch.trim().is_empty() || base_branch == job_branch {
            return Err(GitError::Invalid("invalid base branch"));
        }
        validate_oid(expected_base_sha)?;
        validate_oid(head_sha)?;
        if expected_base_sha == head_sha {
            return Err(GitError::Invalid(
                "job branch has no commits ahead of base branch",
            ));
        }
        ensure_real(mirror)?;
        let base_ref = format!("refs/heads/{base_branch}");
        let job_ref = format!("refs/heads/{job_branch}");
        self.require(
            repo,
            ["check-ref-format", base_ref.as_str()],
            "invalid base branch",
        )?;
        self.require(
            repo,
            ["check-ref-format", job_ref.as_str()],
            "invalid job branch",
        )?;
        if self.oid(mirror, &format!("{head_sha}^{{commit}}"))? != head_sha {
            return Err(GitError::Invalid("gate head is not a commit of the mirror"));
        }
        self.verify_is_ancestor(
            mirror,
            expected_base_sha,
            head_sha,
            "gate head does not descend from base branch baseline",
            "verify gate head ancestry",
        )?;

        let local_tmp = format!("refs/polyclave-ff/{head_sha}");
        self.stage_commit_into_repo(repo, mirror, head_sha, &local_tmp)?;
        let outcome = (|| -> Result<()> {
            let job_tip = self.ref_tip(repo, &job_ref)?;
            let move_job = job_tip.as_deref() != Some(head_sha);
            let job_wt = if move_job {
                if let Some(ref tip) = job_tip {
                    self.verify_is_ancestor(
                        repo,
                        tip,
                        head_sha,
                        "job branch has diverged from the approved gate head",
                        "verify job branch ancestry",
                    )?;
                }
                self.checked_out_clean_worktree(
                    repo,
                    &job_ref,
                    "job branch is checked out in a dirty worktree",
                )?
            } else {
                None
            };

            let Some(base_tip) = self.ref_tip(repo, &base_ref)? else {
                return Err(GitError::Invalid(
                    "base branch does not exist in repository",
                ));
            };
            self.verify_is_ancestor(
                repo,
                &base_tip,
                head_sha,
                "base branch has diverged from job branch; cannot fast-forward",
                "verify base branch fast-forward",
            )?;
            if base_tip != expected_base_sha {
                return Err(GitError::Invalid("base branch moved since gate admission"));
            }
            let base_wt = self.checked_out_clean_worktree(
                repo,
                &base_ref,
                "base branch is checked out in a dirty worktree",
            )?;

            before_apply(job_tip.as_deref())?;
            if move_job {
                let old_job = job_tip
                    .as_deref()
                    .unwrap_or("0000000000000000000000000000000000000000");
                self.apply_fast_forward_ref(FastForwardTarget {
                    repo,
                    dest_ref: &job_ref,
                    expected_old_sha: old_job,
                    new_head: head_sha,
                    checked_out_wt: job_wt.as_deref(),
                    local_tmp: &local_tmp,
                    msgs: JOB_FF_MESSAGES,
                })?;
            }
            self.apply_fast_forward_ref(FastForwardTarget {
                repo,
                dest_ref: &base_ref,
                expected_old_sha: expected_base_sha,
                new_head: head_sha,
                checked_out_wt: base_wt.as_deref(),
                local_tmp: &local_tmp,
                msgs: BASE_FF_MESSAGES,
            })?;
            Ok(())
        })();
        let _ = self.git(repo, ["update-ref", "-d", &local_tmp]);
        outcome
    }

    fn fast_forward_job_branch_inner(
        &self,
        repo: &Path,
        mirror: &Path,
        job_branch: &str,
        expected_tip: &str,
        new_head: &str,
    ) -> Result<()> {
        if !job_branch.starts_with("lead/") {
            return Err(GitError::Invalid("job branch must start with lead/"));
        }
        validate_oid(expected_tip)?;
        validate_oid(new_head)?;
        ensure_real(mirror)?;
        let dest = format!("refs/heads/{job_branch}");
        self.require(
            repo,
            ["check-ref-format", dest.as_str()],
            "invalid job branch",
        )?;
        if self.oid(mirror, &format!("{new_head}^{{commit}}"))? != new_head {
            return Err(GitError::Invalid(
                "revised head is not a commit of the mirror",
            ));
        }
        if expected_tip == new_head {
            return Err(GitError::Invalid(
                "revised head did not advance past the current job branch tip",
            ));
        }
        self.verify_is_ancestor(
            mirror,
            expected_tip,
            new_head,
            "revised head is not a fast-forward from current job branch head",
            "verify job branch fast-forward",
        )?;
        let current = self.ref_tip(repo, &dest)?;
        if current.as_deref() != Some(expected_tip) {
            return Err(GitError::Invalid(
                "job branch tip moved before fast-forward",
            ));
        }
        let wt_path = self.checked_out_clean_worktree(
            repo,
            &dest,
            "job branch is checked out in a dirty worktree",
        )?;
        let local_tmp = format!("refs/polyclave-ff/{new_head}");
        self.stage_commit_into_repo(repo, mirror, new_head, &local_tmp)?;
        let outcome = self.apply_fast_forward_ref(FastForwardTarget {
            repo,
            dest_ref: &dest,
            expected_old_sha: expected_tip,
            new_head,
            checked_out_wt: wt_path.as_deref(),
            local_tmp: &local_tmp,
            msgs: JOB_FF_MESSAGES,
        });
        let _ = self.git(repo, ["update-ref", "-d", &local_tmp]);
        outcome
    }

    fn checked_out_worktree_for_branch(
        &self,
        repo: &Path,
        branch_ref: &str,
    ) -> Result<Option<PathBuf>> {
        let out = self.require(
            repo,
            ["worktree", "list", "--porcelain"],
            "list repository worktrees",
        )?;
        let mut current_path: Option<PathBuf> = None;
        for line in out.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                current_path = Some(PathBuf::from(path));
            } else if let Some(branch) = line.strip_prefix("branch ") {
                if branch == branch_ref {
                    return Ok(current_path.map(|p| canonical_real_path(&p).unwrap_or(p)));
                }
            } else if line.is_empty() {
                current_path = None;
            }
        }
        Ok(None)
    }

    pub fn staging_path(&self, a: &AttemptGit) -> PathBuf {
        self.root.join("staging").join(format!("{}.git", a.name()))
    }
}

/// What [`MirrorManager::publish_result_branch`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublishOutcome {
    Moved,
    AlreadyAtHead,
}

struct FastForwardTarget<'a> {
    repo: &'a Path,
    dest_ref: &'a str,
    expected_old_sha: &'a str,
    new_head: &'a str,
    checked_out_wt: Option<&'a Path>,
    local_tmp: &'a str,
    msgs: FastForwardMessages,
}

#[derive(Clone, Copy)]
struct FastForwardMessages {
    dirty: &'static str,
    moved: &'static str,
    merge_failed: &'static str,
    cas_failed: &'static str,
    mismatch: &'static str,
}

const JOB_FF_MESSAGES: FastForwardMessages = FastForwardMessages {
    dirty: "job branch is checked out in a dirty worktree",
    moved: "job branch tip moved before fast-forward",
    merge_failed: "job branch fast-forward merge failed in checked-out worktree",
    cas_failed: "job branch compare-and-swap update-ref failed",
    mismatch: "job branch differs from revised head after fast-forward",
};

const BASE_FF_MESSAGES: FastForwardMessages = FastForwardMessages {
    dirty: "base branch is checked out in a dirty worktree",
    moved: "base branch moved since gate admission",
    merge_failed: "base branch fast-forward merge failed in checked-out worktree",
    cas_failed: "base branch compare-and-swap update-ref failed",
    mismatch: "base branch differs from gate head after fast-forward",
};

#[derive(Debug, Eq, PartialEq, serde::Serialize)]
pub struct CommitSummary {
    pub files: String,
    pub commits: String,
}

pub(crate) fn ensure_real(path: &Path) -> Result<()> {
    if !std::fs::symlink_metadata(path)?.file_type().is_dir() || canonical_real_path(path)? != path
    {
        return Err(GitError::Invalid("managed directory was relocated"));
    }
    Ok(())
}
fn private_subdir(path: &Path) -> Result<()> {
    match create_private_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => ensure_real(path),
        Err(e) => Err(e.into()),
    }
}
fn validate_id(id: &str) -> Result<()> {
    if id.len() != 9
        || !id.starts_with('r')
        || !id[1..]
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(GitError::Invalid("invalid run identifier"));
    }
    Ok(())
}
pub(crate) fn validate_attempt(a: &AttemptGit) -> Result<()> {
    validate_id(&a.run.id)?;
    if a.number == 0 {
        return Err(GitError::Invalid("invalid Attempt generation"));
    }
    Ok(())
}
pub(crate) fn validate_oid(oid: &str) -> Result<()> {
    if oid.len() != 40
        || !oid
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(GitError::Invalid("expected a full SHA-1 commit id"));
    }
    Ok(())
}

impl MirrorManager {
    /// Bounded read of authoritative mirror evidence, never from a Worker's cwd.
    pub fn review_diff(
        &self,
        a: &AttemptGit,
        tip: &str,
        allow_path: impl Fn(&str) -> bool,
    ) -> Result<(Vec<String>, String)> {
        self.with_repo(&a.run.repo, |repo| {
            self.validate_run(&a.run, repo)?;
            validate_attempt(a)?;
            validate_oid(tip)?;
            let range = format!("{}..{tip}", a.run.base);
            let names = self.git(
                &a.run.mirror,
                [
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    "--name-only",
                    "-z",
                    &range,
                    "--",
                ],
            )?;
            if !names.status.success() {
                return Err(GitError::Command("read review changed paths"));
            }
            if names.stdout.len() > 131_072 {
                return Err(GitError::Invalid("too many changed paths"));
            }
            let names = std::str::from_utf8(&names.stdout)
                .map_err(|_| GitError::Invalid("non-Unicode review path"))?;
            let files: Vec<String> = names
                .split('\0')
                .filter(|p| !p.is_empty() && allow_path(p))
                .take(100)
                .map(str::to_owned)
                .collect();
            if files.is_empty() {
                return Ok((files, String::new()));
            }
            let mut args: Vec<&str> = vec![
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                &range,
                "--",
            ];
            args.extend(files.iter().map(String::as_str));
            let output = self.require(&a.run.mirror, args, "read review diff")?;
            let mut diff =
                output[..output.floor_char_boundary(output.len().min(32_768))].to_owned();
            if diff.len() < output.len() {
                diff.push_str("\n[Diff truncated by host]");
            }
            Ok((files, diff))
        })
    }
}

/// Removes credentials from a remote URL: all userinfo of an `http(s)://` URL
/// (a token may sit in the user name), and any `:password` part elsewhere.
/// scp-like `user@host:path` addresses carry no password and stay as they are.
pub fn strip_url_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return url.to_owned();
    };
    let lower = scheme.to_ascii_lowercase();
    if lower == "http" || lower == "https" {
        return format!("{scheme}://{host}{path}");
    }
    let user = userinfo.split(':').next().unwrap_or_default();
    if user.is_empty() {
        format!("{scheme}://{host}{path}")
    } else {
        format!("{scheme}://{user}@{host}{path}")
    }
}

#[cfg(test)]
mod tests {
    use super::strip_url_credentials;

    #[cfg(unix)]
    #[test]
    fn revoking_live_broker_git_releases_the_mirror_without_staging_a_commit() {
        use super::{AttemptGit, BranchCheck, GitError, MirrorManager};
        use std::{
            fs::{self, OpenOptions},
            io::Write,
            os::unix::fs::PermissionsExt,
            process::Command,
            sync::mpsc,
            time::Duration,
        };

        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let mut mirror = MirrorManager::new(temp.path()).unwrap();
        let repo = polyclave_os::canonical_real_path(&repo).unwrap();
        mirror
            .require(&repo, ["init", "-b", "main", "--template="], "init")
            .unwrap();
        mirror
            .require(&repo, ["config", "user.name", "Test"], "config")
            .unwrap();
        mirror
            .require(
                &repo,
                [
                    "config",
                    "user.email",
                    &format!("{}@{}", "test", "example.invalid"),
                ],
                "config",
            )
            .unwrap();
        mirror
            .require(
                &repo,
                [
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit",
                    "--allow-empty",
                    "-m",
                    "base",
                ],
                "base",
            )
            .unwrap();
        let run = mirror.admit(&repo, "r1234abcd", "main").unwrap();
        let attempt = AttemptGit { run, number: 1 };
        let workspace = mirror.prepare_attempt(&attempt).unwrap();
        fs::write(workspace.cwd.join("allowed.txt"), "change").unwrap();

        let root = &mirror.root;
        let fifo = root.join("hold");
        assert!(Command::new("/usr/bin/mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());
        let mut release = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fifo)
            .unwrap();
        let wrapper = root.join("stall-git");
        let started = root.join("started");
        fs::write(
            &wrapper,
            r#"#!/bin/sh
for arg do
  if [ "$arg" = "--trailer" ]; then
    dir=${0%/*}
    : > "$dir/started"
    read -r line < "$dir/hold"
    break
  fi
done
exec git "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        mirror.git = wrapper;

        let (tx, rx) = mpsc::channel();
        let child_attempt = attempt.clone();
        let child_started = started.clone();
        let job = std::thread::spawn(move || {
            let result = mirror.commit_and_stage(
                &child_attempt,
                None,
                "change",
                None,
                &["allowed.txt".into()],
                move || !child_started.exists(),
            );
            tx.send(result).unwrap();
            mirror
        });
        let result = rx.recv_timeout(Duration::from_secs(15));
        if result.is_err() {
            writeln!(release, "unblock failed test").unwrap();
        }
        let mirror = job.join().unwrap();
        assert!(started.exists());
        assert!(matches!(
            result.unwrap(),
            Err(GitError::Invalid("Turn is no longer authorized to stage"))
        ));
        assert_eq!(mirror.reconcile(&attempt), BranchCheck::Absent);
        assert_eq!(
            mirror
                .commit_stage_dir(&attempt)
                .read_dir()
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn fast_forward_job_branch_advances_clean_and_refuses_non_ff_and_dirty_checkout() {
        use super::{GitError, MirrorManager};
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let mirror_mgr = MirrorManager::new(temp.path()).unwrap();
        let repo = polyclave_os::canonical_real_path(&repo).unwrap();
        let git = |args: &[&str]| {
            mirror_mgr
                .require(&repo, args.iter().copied(), "git fixture")
                .unwrap()
        };
        git(&["init", "-b", "main", "--template="]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "core.eol", "lf"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
        fs::write(repo.join("a.txt"), "base\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);
        let base = git(&["rev-parse", "HEAD"]);

        git(&["checkout", "-b", "lead/job-ff"]);
        fs::write(repo.join("a.txt"), "c1\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "c1"]);
        let c1 = git(&["rev-parse", "HEAD"]);

        let bare = temp.path().join("bare.git");
        mirror_mgr
            .require(
                temp.path(),
                [
                    "clone",
                    "--bare",
                    repo.to_str().unwrap(),
                    bare.to_str().unwrap(),
                ],
                "clone bare",
            )
            .unwrap();
        let bare = polyclave_os::canonical_real_path(&bare).unwrap();

        let (got_base, got_head) = mirror_mgr
            .resolve_job_branch_range(&repo, &bare, "main", "lead/job-ff")
            .unwrap();
        assert_eq!(got_base, base);
        assert_eq!(got_head, c1);

        // Create c2 (fast-forward from c1) and side (diverged from base, not ff from c1) in a work clone pushed to bare.
        let scratch = temp.path().join("scratch");
        mirror_mgr
            .require(
                temp.path(),
                [
                    "clone",
                    "-c",
                    "core.autocrlf=false",
                    "-c",
                    "core.eol=lf",
                    bare.to_str().unwrap(),
                    scratch.to_str().unwrap(),
                ],
                "clone scratch",
            )
            .unwrap();
        mirror_mgr
            .require(&scratch, ["config", "core.autocrlf", "false"], "cfg")
            .unwrap();
        mirror_mgr
            .require(&scratch, ["config", "core.eol", "lf"], "cfg")
            .unwrap();
        mirror_mgr
            .require(&scratch, ["config", "user.name", "Test"], "cfg")
            .unwrap();
        mirror_mgr
            .require(
                &scratch,
                ["config", "user.email", "test@example.invalid"],
                "cfg",
            )
            .unwrap();
        mirror_mgr
            .require(&scratch, ["checkout", "-B", "work", &c1], "checkout c1")
            .unwrap();
        fs::write(scratch.join("a.txt"), "c2\n").unwrap();
        mirror_mgr.require(&scratch, ["add", "."], "add").unwrap();
        mirror_mgr
            .require(&scratch, ["commit", "-m", "c2"], "c2")
            .unwrap();
        let c2 = mirror_mgr.oid(&scratch, "HEAD").unwrap();
        mirror_mgr
            .require(
                &scratch,
                ["push", bare.to_str().unwrap(), "HEAD:refs/heads/ff-c2"],
                "push c2",
            )
            .unwrap();

        mirror_mgr
            .require(&scratch, ["checkout", "-B", "side", &base], "checkout base")
            .unwrap();
        fs::write(scratch.join("side.txt"), "side\n").unwrap();
        mirror_mgr.require(&scratch, ["add", "."], "add").unwrap();
        mirror_mgr
            .require(&scratch, ["commit", "-m", "side"], "side")
            .unwrap();
        let side = mirror_mgr.oid(&scratch, "HEAD").unwrap();
        mirror_mgr
            .require(
                &scratch,
                ["push", bare.to_str().unwrap(), "HEAD:refs/heads/side"],
                "push side",
            )
            .unwrap();

        // Dirty checked-out lead/job-ff must be refused.
        fs::write(repo.join("untracked.txt"), "dirty\n").unwrap();
        let dirty_err = mirror_mgr
            .fast_forward_job_branch(&repo, &bare, "lead/job-ff", &c1, &c2)
            .unwrap_err();
        assert!(matches!(dirty_err, GitError::Invalid(m) if m.contains("dirty")));
        fs::remove_file(repo.join("untracked.txt")).unwrap();

        // Non-fast-forward must be refused.
        git(&["checkout", "main"]);
        let non_ff_err = mirror_mgr
            .fast_forward_job_branch(&repo, &bare, "lead/job-ff", &c1, &side)
            .unwrap_err();
        assert!(matches!(non_ff_err, GitError::Invalid(m) if m.contains("fast-forward")));
        assert_eq!(git(&["rev-parse", "refs/heads/lead/job-ff"]), c1);

        // Clean fast-forward succeeds.
        mirror_mgr
            .fast_forward_job_branch(&repo, &bare, "lead/job-ff", &c1, &c2)
            .unwrap();
        assert_eq!(git(&["rev-parse", "refs/heads/lead/job-ff"]), c2);
    }

    #[test]
    fn merge_local_job_branch_handles_checked_out_cas_dirty_and_non_ff() {
        use super::{GitError, MirrorManager};
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let mirror_mgr = MirrorManager::new(temp.path()).unwrap();
        let repo = polyclave_os::canonical_real_path(&repo).unwrap();
        let git = |args: &[&str]| {
            mirror_mgr
                .require(&repo, args.iter().copied(), "git fixture")
                .unwrap()
        };
        git(&["init", "-b", "main", "--template="]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "core.eol", "lf"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
        fs::write(repo.join("a.txt"), "base\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);
        let base = git(&["rev-parse", "HEAD"]);

        git(&["checkout", "-b", "lead/job-merge"]);
        fs::write(repo.join("a.txt"), "c1\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "c1"]);
        let c1 = git(&["rev-parse", "HEAD"]);

        fs::write(repo.join("b.txt"), "c2\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "c2"]);
        let c2 = git(&["rev-parse", "HEAD"]);

        let bare = temp.path().join("bare.git");
        mirror_mgr
            .require(
                temp.path(),
                [
                    "clone",
                    "--bare",
                    repo.to_str().unwrap(),
                    bare.to_str().unwrap(),
                ],
                "clone bare",
            )
            .unwrap();
        let bare = polyclave_os::canonical_real_path(&bare).unwrap();

        // 1. Job branch behind c2 (`c1`) and checked out in dirty worktree -> refused, main untouched.
        git(&["reset", "--hard", &c1]);
        fs::write(repo.join("dirty-job.txt"), "keep\n").unwrap();
        let job_dirty_err = mirror_mgr
            .merge_local_job_branch(&repo, &bare, "main", "lead/job-merge", &base, &c2)
            .unwrap_err();
        assert!(matches!(job_dirty_err, GitError::Invalid(m) if m.contains("dirty")));
        assert_eq!(git(&["rev-parse", "refs/heads/main"]), base);
        assert_eq!(
            fs::read_to_string(repo.join("dirty-job.txt")).unwrap(),
            "keep\n"
        );
        fs::remove_file(repo.join("dirty-job.txt")).unwrap();

        // 2. main NOT checked out (HEAD on lead/job-merge): CAS refuses when main moved forward to c1 != base.
        git(&["update-ref", "refs/heads/main", &c1, &base]);
        let cas_err = mirror_mgr
            .merge_local_job_branch(&repo, &bare, "main", "lead/job-merge", &base, &c2)
            .unwrap_err();
        assert!(matches!(cas_err, GitError::Invalid(m) if m.contains("moved")));
        assert_eq!(git(&["rev-parse", "refs/heads/main"]), c1);

        // Reset main to base while HEAD is still on lead/job-merge (and lead/job-merge is still at c1):
        // merge_local_job_branch advances both lead/job-merge and main via CAS update-ref.
        git(&["update-ref", "refs/heads/main", &base, &c1]);
        mirror_mgr
            .merge_local_job_branch(&repo, &bare, "main", "lead/job-merge", &base, &c2)
            .unwrap();
        assert_eq!(git(&["rev-parse", "refs/heads/main"]), c2);
        assert_eq!(git(&["rev-parse", "refs/heads/lead/job-merge"]), c2);
        assert_eq!(fs::read_to_string(repo.join("b.txt")).unwrap(), "c2\n");

        // 3. main checked out cleanly updates working tree via `merge --ff-only`.
        git(&["checkout", "main"]);
        git(&["reset", "--hard", &base]);
        assert!(!repo.join("b.txt").exists());
        mirror_mgr
            .merge_local_job_branch(&repo, &bare, "main", "lead/job-merge", &base, &c2)
            .unwrap();
        assert_eq!(git(&["rev-parse", "refs/heads/main"]), c2);
        assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "c1\n");
        assert_eq!(fs::read_to_string(repo.join("b.txt")).unwrap(), "c2\n");
    }

    #[test]
    fn strips_credentials_from_remote_urls() {
        for (raw, clean) in [
            (
                "https://tok@example.com/o/r.git",
                "https://example.com/o/r.git",
            ),
            (
                "HTTPS://u:p@example.com/o/r.git",
                "HTTPS://example.com/o/r.git",
            ),
            ("https://example.com/o/r", "https://example.com/o/r"),
            (
                "ssh://git:pw@example.com/o/r.git",
                "ssh://git@example.com/o/r.git",
            ),
            (
                "ssh://git@example.com/o/r.git",
                "ssh://git@example.com/o/r.git",
            ),
            ("git@example.com:o/r.git", "git@example.com:o/r.git"),
            ("/local/path", "/local/path"),
        ] {
            assert_eq!(strip_url_credentials(raw), clean, "{raw}");
        }
    }

    #[test]
    fn resolves_main_branch_and_lists_job_branch_commits_with_trailers() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{:?}: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        std::fs::create_dir_all(&repo).unwrap();
        git(&["init", "-b", "trunk", "--template="]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
        std::fs::write(repo.join("f.txt"), "base\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);
        let base_sha = git(&["rev-parse", "HEAD"]);

        let mgr = super::MirrorManager::new(dir.path()).unwrap();
        assert_eq!(mgr.resolve_repo_main_branch(&repo).unwrap(), "trunk");

        git(&["checkout", "-b", "lead/my-job"]);
        std::fs::write(repo.join("f.txt"), "c1\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "c1", "--trailer", "Run-Id: r1"]);
        let c1 = git(&["rev-parse", "HEAD"]);
        // On a lead/* branch, `resolve_repo_main_branch` falls back to `trunk` only if named main/master/origin;
        // once a `main` branch exists it picks `main` over checked-out `lead/*`.
        git(&["branch", "main", &base_sha]);
        assert_eq!(mgr.resolve_repo_main_branch(&repo).unwrap(), "main");

        let commits = mgr.job_branch_range_commits(&repo, &base_sha, &c1).unwrap();
        assert_eq!(commits, vec![(c1, vec!["r1".to_owned()])]);
        assert!(mgr.validate_job_branch_name(&repo, "lead/my-job").is_ok());
        assert!(mgr.validate_job_branch_name(&repo, "lead/").is_err());
        assert!(mgr.validate_job_branch_name(&repo, "main").is_err());
        assert!(mgr
            .validate_job_branch_name(&repo, "lead/bad..ref")
            .is_err());
    }

    #[test]
    fn merge_local_job_branch_respects_global_autocrlf_in_linked_worktree() {
        use super::{GitError, MirrorManager};
        use std::{fs, path::Path};

        if std::env::var_os("POLYCLAVE_AUTOCRLF_TEST").is_none() {
            let cfg_dir = tempfile::tempdir().unwrap();
            let cfg = cfg_dir.path().join("gitconfig");
            fs::write(&cfg, "[core]\n\tautocrlf = true\n").unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "mirror::tests::merge_local_job_branch_respects_global_autocrlf_in_linked_worktree",
                ])
                .env("POLYCLAVE_AUTOCRLF_TEST", "1")
                .env("GIT_CONFIG_GLOBAL", cfg)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }

        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let mirror_mgr = MirrorManager::new(temp.path()).unwrap();
        let repo = polyclave_os::canonical_real_path(&repo).unwrap();
        let user_git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        user_git(&repo, &["init", "-b", "main", "--template="]);
        user_git(&repo, &["config", "user.name", "Test"]);
        user_git(&repo, &["config", "user.email", "test@example.invalid"]);
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
        user_git(&repo, &["add", "."]);
        user_git(&repo, &["commit", "-m", "base"]);
        let base = user_git(&repo, &["rev-parse", "HEAD"]);

        user_git(&repo, &["checkout", "-b", "lead/job-autocrlf"]);
        fs::write(repo.join("src/one.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
        user_git(&repo, &["add", "."]);
        user_git(&repo, &["commit", "-m", "c1"]);
        let c2 = user_git(&repo, &["rev-parse", "HEAD"]);

        let bare = temp.path().join("bare.git");
        mirror_mgr
            .require(
                temp.path(),
                [
                    "clone",
                    "--bare",
                    repo.to_str().unwrap(),
                    bare.to_str().unwrap(),
                ],
                "clone bare",
            )
            .unwrap();
        let bare = polyclave_os::canonical_real_path(&bare).unwrap();

        let wt_main = temp.path().join("wt-main");
        user_git(
            &repo,
            &["worktree", "add", wt_main.to_str().unwrap(), "main"],
        );
        let wt_main = polyclave_os::canonical_real_path(&wt_main).unwrap();

        // Dirty linked worktree is refused and cleans up all temporary refs.
        fs::write(wt_main.join("src/base.rs"), "pub fn dirty() {}\n").unwrap();
        let dirty_err = mirror_mgr
            .merge_local_job_branch(&repo, &bare, "main", "lead/job-autocrlf", &base, &c2)
            .unwrap_err();
        assert!(matches!(dirty_err, GitError::Invalid(m) if m.contains("dirty")));
        assert!(user_git(&repo, &["for-each-ref", "refs/polyclave-ff"]).is_empty());
        assert!(user_git(&bare, &["for-each-ref", "refs/polyclave-publish-job"]).is_empty());

        // Restoring with user's git (`core.autocrlf=true` from global config) writes CRLF
        // and leaves the file racily clean in the worktree index; merge_local_job_branch must succeed.
        user_git(&wt_main, &["checkout", "--", "src/base.rs"]);
        assert_eq!(
            fs::read(wt_main.join("src/base.rs")).unwrap(),
            b"pub fn base() {}\r\n"
        );
        mirror_mgr
            .merge_local_job_branch(&repo, &bare, "main", "lead/job-autocrlf", &base, &c2)
            .unwrap();
        assert_eq!(user_git(&repo, &["rev-parse", "refs/heads/main"]), c2);
        assert_eq!(user_git(&wt_main, &["rev-parse", "HEAD"]), c2);
        assert_eq!(
            fs::read(wt_main.join("src/one.rs")).unwrap(),
            b"pub fn one() -> i32 { 1 }\r\n"
        );
        assert!(user_git(&repo, &["for-each-ref", "refs/polyclave-ff"]).is_empty());
        assert!(user_git(&bare, &["for-each-ref", "refs/polyclave-publish-job"]).is_empty());
    }
}
