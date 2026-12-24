use crate::{classify::BranchCheck, GitError};
use polyclave_os::{canonical_real_path, create_private_dir, resolve_cli_binary};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
};

type Result<T> = std::result::Result<T, GitError>;
type RepoLocks = HashMap<PathBuf, Weak<Mutex<()>>>;
type GitOutput = dyn Fn(Command) -> Result<Output> + Send + Sync;
type RunCancelMap = HashMap<String, Arc<AtomicBool>>;

#[derive(Default)]
struct GitCancelState {
    shutdown: Mutex<Vec<Weak<AtomicBool>>>,
    runs: Mutex<Vec<Weak<Mutex<RunCancelMap>>>>,
}

impl GitCancelState {
    fn register_shutdown(&self, flag: Weak<AtomicBool>) {
        if let Ok(mut flags) = self.shutdown.lock() {
            flags.retain(|existing| existing.strong_count() > 0);
            if !flags.iter().any(|existing| Weak::ptr_eq(existing, &flag)) {
                flags.push(flag);
            }
        }
    }

    fn register_runs(&self, map: Weak<Mutex<RunCancelMap>>) {
        if let Ok(mut maps) = self.runs.lock() {
            maps.retain(|existing| existing.strong_count() > 0);
            if !maps.iter().any(|existing| Weak::ptr_eq(existing, &map)) {
                maps.push(map);
            }
        }
    }

    fn is_shutting_down(&self) -> bool {
        let flags: Vec<Arc<AtomicBool>> = self
            .shutdown
            .lock()
            .map(|guard| guard.iter().filter_map(Weak::upgrade).collect())
            .unwrap_or_default();
        flags.iter().any(|flag| flag.load(Ordering::Acquire))
    }

    fn is_run_cancelled(&self, run_id: &str) -> bool {
        let maps: Vec<Arc<Mutex<RunCancelMap>>> = self
            .runs
            .lock()
            .map(|guard| guard.iter().filter_map(Weak::upgrade).collect())
            .unwrap_or_default();
        for map in maps {
            let cancelled = map
                .lock()
                .ok()
                .and_then(|guard| guard.get(run_id).cloned())
                .is_some_and(|flag| flag.load(Ordering::Acquire));
            if cancelled {
                return true;
            }
        }
        false
    }

    fn check(&self, owner_run_id: Option<&str>) -> std::io::Result<()> {
        if self.is_shutting_down() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                crate::runs::DAEMON_SHUTDOWN,
            ));
        }
        if let Some(run_id) = owner_run_id {
            if self.is_run_cancelled(run_id) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "run cancelled",
                ));
            }
        }
        Ok(())
    }
}

thread_local! {
    static CURRENT_RUN_ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn current_run_id() -> Option<String> {
    CURRENT_RUN_ID.with(|cell| cell.borrow().clone())
}

struct RunScopeGuard(Option<String>);

impl Drop for RunScopeGuard {
    fn drop(&mut self) {
        CURRENT_RUN_ID.with(|cell| {
            *cell.borrow_mut() = self.0.take();
        });
    }
}

/// A local delivery always refers to two named refs and one reviewed range.
#[derive(Clone, Copy)]
pub struct LocalMerge<'a> {
    pub base_branch: &'a str,
    pub job_branch: &'a str,
    pub expected_base_sha: &'a str,
    pub head_sha: &'a str,
}

/// One prepared move of a local `lead/<job>` branch.
#[derive(Clone, Copy)]
pub struct JobBranchUpdate<'a> {
    pub base_branch: &'a str,
    pub base_sha: &'a str,
    pub job_branch: &'a str,
    pub head_sha: &'a str,
}

/// See [`MirrorManager::job_branch_scratch`].
pub struct JobBranchScratch {
    path: PathBuf,
    /// The committer set in the user's repository, if it is a noreply identity.
    repo_committer: Option<GitIdentity>,
}

impl JobBranchScratch {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for JobBranchScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Name and email.
type GitIdentity = (String, String);

/// Written when neither the source commit nor the repository has a usable one.
const FALLBACK_COMMITTER: (&str, &str) = ("Polyclave Hub", "noreply@github.com");

/// The identity, if `scripts/privacy-scan.sh` accepts it in a commit header and
/// it shows no other address: `…@users.noreply.github.com` or exactly
/// `noreply@github.com`, and no `@` in the name.
fn noreply_identity(name: &str, email: &str) -> Option<GitIdentity> {
    let allowed = email == "noreply@github.com"
        || email
            .strip_suffix("@users.noreply.github.com")
            .is_some_and(|user| {
                !user.is_empty()
                    && user
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._%+-[]".contains(&b))
            });
    // Git refuses a name made only of punctuation.
    let named = name.chars().any(char::is_alphanumeric) && !name.contains('@');
    (allowed && named).then(|| (name.to_owned(), email.to_owned()))
}

const ZERO_OID: &str = "0000000000000000000000000000000000000000";

pub struct MirrorManager {
    pub(crate) root: PathBuf,
    git: PathBuf,
    hooks: PathBuf,
    output: Option<Box<GitOutput>>,
    cancel: Arc<GitCancelState>,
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
            output: None,
            cancel: Arc::new(GitCancelState::default()),
        })
    }

    pub(crate) fn register_shutdown_flag(&self, flag: Weak<AtomicBool>) {
        self.cancel.register_shutdown(flag);
    }

    pub(crate) fn register_run_cancels(&self, cancels: Weak<Mutex<RunCancelMap>>) {
        self.cancel.register_runs(cancels);
    }

    pub(crate) fn with_run_scope<T>(&self, run_id: &str, job: impl FnOnce() -> T) -> T {
        let previous = CURRENT_RUN_ID.with(|cell| cell.borrow_mut().replace(run_id.to_owned()));
        let _guard = RunScopeGuard(previous);
        job()
    }

    pub(crate) fn with_git_output(
        &self,
        output: impl Fn(Command) -> Result<Output> + Send + Sync + 'static,
    ) -> Self {
        Self {
            root: self.root.clone(),
            git: self.git.clone(),
            hooks: self.hooks.clone(),
            output: Some(Box::new(output)),
            cancel: self.cancel.clone(),
        }
    }

    /// All host instances, standalone helpers and cleanup share this lock,
    /// including different linked worktrees of the same repository. This is
    /// *not* a lock on external Git clients; each mutation must check its refs.
    pub fn reference_lock(repo: &Path) -> Result<Arc<Mutex<()>>> {
        static LOCKS: OnceLock<Mutex<RepoLocks>> = OnceLock::new();
        let common = if repo.join(".git").is_dir() {
            canonical_real_path(&repo.join(".git"))?
        } else {
            let mgr = Self::standalone()?;
            let path = mgr.require(
                repo,
                ["rev-parse", "--path-format=absolute", "--git-common-dir"],
                "resolve shared Git directory",
            )?;
            canonical_real_path(Path::new(&path))?
        };
        let mut locks = LOCKS
            .get_or_init(Mutex::default)
            .lock()
            .map_err(|_| GitError::Invalid("repository locks unavailable"))?;
        locks.retain(|_, lock| lock.strong_count() > 0);
        let entry = locks.entry(common).or_default();
        if let Some(lock) = entry.upgrade() {
            return Ok(lock);
        }
        let lock = Arc::new(Mutex::new(()));
        *entry = Arc::downgrade(&lock);
        Ok(lock)
    }

    fn standalone() -> Result<Self> {
        Ok(Self {
            root: PathBuf::new(),
            git: resolve_cli_binary(Path::new("git"))?,
            hooks: PathBuf::new(),
            output: None,
            cancel: Arc::new(GitCancelState::default()),
        })
    }

    pub(crate) fn with_repo<T>(
        &self,
        repo: &Path,
        job: impl FnOnce(&Path) -> Result<T>,
    ) -> Result<T> {
        let repo = canonical_real_path(repo)?;
        let lock = Self::reference_lock(&repo)?;
        let _guard = lock
            .lock()
            .map_err(|_| GitError::Invalid("repository lock unavailable"))?;
        if !Arc::ptr_eq(&lock, &Self::reference_lock(&repo)?) {
            return Err(GitError::Invalid(
                "repository changed while waiting for reference lock",
            ));
        }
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
        self.git_with_env(dir, &[], args)
    }

    fn git_with_env<I, S>(&self, dir: &Path, env: &[(&str, &str)], args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.base_git_command(dir, true);
        cmd.envs(env.iter().copied()).args(args);
        if let Some(output) = &self.output {
            return output(cmd);
        }
        if self.root.as_os_str().is_empty() {
            return Ok(cmd.output()?);
        }
        let stage_root = self.root.join("commit-stage");
        if !stage_root.is_dir() {
            return Ok(cmd.output()?);
        }
        struct GitScratch(PathBuf);
        impl Drop for GitScratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let scratch = GitScratch(stage_root.join(format!("git-{}", uuid::Uuid::new_v4().simple())));
        create_private_dir(&scratch.0)?;
        let owner_run_id = current_run_id();
        let out = polyclave_os::cancellable_output(cmd, &scratch.0, || {
            self.cancel.check(owner_run_id.as_deref())
        })?;
        Ok(out)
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

    pub(crate) fn ref_tip(&self, repo: &Path, name: &str) -> Result<Option<String>> {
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
            // Do not re-resolve a mutable source between the check and pullback.
            self.fetch(repo, &a.run.mirror, &format!("{result}:{dest}"))?;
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
        let mgr = Self::standalone()?;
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
        let mgr = Self::standalone()?;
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

    /// Opens a private scratch repository that can read every commit of `repo`
    /// and `mirror` through Git alternates. Nothing done in it reaches either
    /// repository until [`Self::publish_job_branch`], and dropping it removes
    /// the directory.
    pub fn job_branch_scratch(&self, repo: &Path, mirror: &Path) -> Result<JobBranchScratch> {
        let repo = canonical_real_path(repo)?;
        ensure_real(mirror)?;
        let mut alternates = String::new();
        for dir in [repo.as_path(), mirror] {
            let objects = self.require(
                dir,
                [
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-path",
                    "objects",
                ],
                "locate Git objects",
            )?;
            // One path per line; a leading quote or hash has its own meaning.
            if objects.contains(['\n', '\r']) || objects.starts_with(['"', '#']) {
                return Err(GitError::Invalid("unsupported Git object directory"));
            }
            alternates.push_str(&objects);
            alternates.push('\n');
        }
        let repo_committer = self.configured_noreply_committer(&repo)?;
        let path = self
            .root
            .join("commit-stage")
            .join(format!("job-{}", uuid::Uuid::new_v4().simple()));
        create_private_dir(&path)?;
        // Owned from here on, so every early return removes the directory.
        let scratch = JobBranchScratch {
            path,
            repo_committer,
        };
        self.require(
            &scratch.path,
            ["init", "-q", "--template=", "--initial-branch=scratch"],
            "create job branch scratch",
        )?;
        let info = scratch.path.join(".git/info");
        std::fs::create_dir_all(&info)?;
        std::fs::create_dir_all(scratch.path.join(".git/objects/info"))?;
        std::fs::write(
            scratch.path.join(".git/objects/info/alternates"),
            alternates,
        )?;
        // Files are checked out byte for byte. A user's attributes, line-ending
        // settings or filters must not change what is replayed.
        std::fs::write(
            info.join("attributes"),
            "* -text !eol !filter !ident !working-tree-encoding\n",
        )?;
        let no_attributes = info.join("no-user-attributes");
        std::fs::write(&no_attributes, "")?;
        for (key, value) in [
            ("core.attributesFile", no_attributes.as_os_str()),
            ("core.autocrlf", OsStr::new("false")),
            ("core.longpaths", OsStr::new("true")),
            // No background process may outlive the call and race the cleanup.
            ("gc.auto", OsStr::new("0")),
            ("maintenance.auto", OsStr::new("false")),
        ] {
            self.require(
                &scratch.path,
                [
                    OsStr::new("config"),
                    OsStr::new("--local"),
                    OsStr::new(key),
                    value,
                ],
                "configure job branch scratch",
            )?;
        }
        Ok(scratch)
    }

    /// The committer in the repository's own Git settings (`committer.*` before
    /// `user.*`, as Git does), if it is a noreply identity. The user's global
    /// settings are not read.
    fn configured_noreply_committer(&self, repo: &Path) -> Result<Option<GitIdentity>> {
        let setting = |field: &str| -> Result<String> {
            for section in ["committer", "user"] {
                let key = format!("{section}.{field}");
                let out = self.git(repo, ["config", "--local", "--get", key.as_str()])?;
                if out.status.success() {
                    return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
                }
            }
            Ok(String::new())
        };
        Ok(noreply_identity(&setting("name")?, &setting("email")?))
    }

    /// Where `source_sha` left the history of `base_sha`: `base_sha` itself when
    /// the source already descends from it. Refuses a source with nothing ahead
    /// of the base, and histories without one single fork point.
    pub fn job_source_fork_point(
        &self,
        scratch: &JobBranchScratch,
        base_sha: &str,
        source_sha: &str,
    ) -> Result<String> {
        for sha in [base_sha, source_sha] {
            validate_oid(sha)?;
            if self.oid(&scratch.path, &format!("{sha}^{{commit}}"))? != sha {
                return Err(GitError::Invalid("expected a commit"));
            }
        }
        let out = self.git(&scratch.path, ["merge-base", "--all", base_sha, source_sha])?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut forks = text.lines();
        let (Some(fork), None, Some(0)) = (forks.next(), forks.next(), out.status.code()) else {
            return Err(GitError::Invalid(
                "source commit has no single fork point from the base branch",
            ));
        };
        validate_oid(fork)?;
        if fork == source_sha {
            return Err(GitError::Invalid(
                "source commit has no commits ahead of the base branch",
            ));
        }
        Ok(fork.to_owned())
    }

    /// Cherry-picks `commits` (the complete linear range after `fork_sha`,
    /// oldest first) onto `base_sha` inside the scratch and returns the new head.
    ///
    /// Each commit keeps its author, message and commit time, and its committer
    /// if that is a noreply identity. Otherwise the committer is the noreply
    /// identity set in the repository, or else [`FALLBACK_COMMITTER`]: a replay
    /// never writes a personal committer address. Nothing depends on the clock,
    /// so the same replay with the same settings gives the same SHA.
    pub fn replay_job_commits(
        &self,
        scratch: &JobBranchScratch,
        base_sha: &str,
        fork_sha: &str,
        commits: &[String],
    ) -> Result<String> {
        validate_oid(base_sha)?;
        if commits.is_empty() {
            return Err(GitError::Invalid("no commits to replay"));
        }
        let dir = scratch.path.as_path();
        let mut committers = Vec::with_capacity(commits.len());
        let mut parent = fork_sha;
        for sha in commits {
            validate_oid(sha)?;
            let text = self.require(
                dir,
                ["show", "-s", "--format=%ct %P%n%cn%n%ce", sha.as_str()],
                "read source commit",
            )?;
            // An empty name or email may be missing at the end.
            let mut lines = text.lines();
            let mut line = || lines.next().unwrap_or_default();
            let (time, parents) = line()
                .split_once(' ')
                .ok_or(GitError::Invalid("source range is not linear"))?;
            if parents != parent {
                return Err(GitError::Invalid("source range is not linear"));
            }
            let (name, email) = noreply_identity(line(), line())
                .or_else(|| scratch.repo_committer.clone())
                .unwrap_or_else(|| {
                    let (name, email) = FALLBACK_COMMITTER;
                    (name.to_owned(), email.to_owned())
                });
            committers.push((name, email, format!("@{time} +0000")));
            parent = sha;
        }
        let no_system = ("GIT_ATTR_NOSYSTEM", "1");
        let checkout = self.git_with_env(
            dir,
            &[no_system],
            ["checkout", "-q", "--detach", base_sha, "--"],
        )?;
        if !checkout.status.success() {
            return Err(GitError::Command("check out the base commit"));
        }
        for (sha, (name, email, date)) in commits.iter().zip(&committers) {
            let picked = self.git_with_env(
                dir,
                &[
                    no_system,
                    ("GIT_COMMITTER_NAME", name),
                    ("GIT_COMMITTER_EMAIL", email),
                    ("GIT_COMMITTER_DATE", date),
                ],
                [
                    "cherry-pick",
                    "--allow-empty",
                    "--allow-empty-message",
                    sha.as_str(),
                ],
            )?;
            if !picked.status.success() {
                let unmerged = self.require(
                    dir,
                    ["diff", "--name-only", "--diff-filter=U"],
                    "inspect replay conflict",
                )?;
                return Err(GitError::Invalid(if unmerged.is_empty() {
                    "a source commit could not be applied or adds nothing to the base branch"
                } else {
                    "source commits conflict with the base branch"
                }));
            }
        }
        self.check_worktree_clean(dir, &[], "replay left uncommitted changes")?;
        let head = self.oid(dir, "HEAD")?;
        if Self::commit_range_hashes_in_dir(dir, base_sha, &head)?.len() != commits.len() {
            return Err(GitError::Invalid("replay changed the number of commits"));
        }
        Ok(head)
    }

    /// Creates or moves the local `refs/heads/lead/<job>` to `update.head_sha`,
    /// a commit prepared in `scratch`, and returns whether the ref changed.
    ///
    /// `admit` runs under the repository lock with the current tip, before the
    /// ref changes; it decides whether that tip may be replaced and may record
    /// the new head. `undo` takes that record back if the ref then cannot be
    /// moved. The move is a compare-and-swap from the admitted tip. No other
    /// branch changes, and a branch that is checked out is never moved.
    pub fn publish_job_branch(
        &self,
        repo: &Path,
        scratch: &JobBranchScratch,
        update: JobBranchUpdate<'_>,
        admit: impl FnOnce(Option<&str>) -> Result<()>,
        undo: impl FnOnce(),
    ) -> Result<bool> {
        let JobBranchUpdate {
            base_branch,
            base_sha,
            job_branch,
            head_sha,
        } = update;
        self.validate_job_branch_name(repo, job_branch)?;
        validate_oid(base_sha)?;
        validate_oid(head_sha)?;
        self.verify_is_ancestor(
            &scratch.path,
            base_sha,
            head_sha,
            "prepared head does not descend from the base branch",
            "verify prepared head ancestry",
        )?;
        self.with_repo(repo, |repo| {
            let base_ref = format!("refs/heads/{base_branch}");
            let job_ref = format!("refs/heads/{job_branch}");
            if self.ref_tip(repo, &base_ref)?.as_deref() != Some(base_sha) {
                return Err(GitError::Invalid(
                    "base branch moved while the job branch was prepared",
                ));
            }
            if self
                .git(repo, ["symbolic-ref", "--quiet", &job_ref])?
                .status
                .code()
                != Some(1)
            {
                return Err(GitError::Invalid("target is not a direct branch ref"));
            }
            let old = self.ref_tip(repo, &job_ref)?;
            if old.as_deref() == Some(head_sha) {
                admit(old.as_deref())?;
                return Ok(false);
            }
            if self
                .checked_out_worktree_for_branch(repo, &job_ref)?
                .is_some()
            {
                return Err(GitError::Invalid(
                    "job branch is checked out; switch that worktree to another branch first",
                ));
            }
            // Bring the objects in under a private ref first, so that nothing is
            // recorded for a head the repository cannot hold.
            let staged = format!("refs/polyclave-prepare/{head_sha}");
            self.require(
                &scratch.path,
                ["update-ref", "--no-deref", &staged, head_sha],
                "stage prepared head",
            )?;
            let outcome = (|| -> Result<()> {
                self.fetch(repo, &scratch.path, &format!("{staged}:{staged}"))?;
                admit(old.as_deref())?;
                let moved = self.require(
                    repo,
                    [
                        "update-ref",
                        "--no-deref",
                        &job_ref,
                        head_sha,
                        old.as_deref().unwrap_or(ZERO_OID),
                    ],
                    "compare-and-swap job branch",
                );
                // A failed command may still have moved the ref, so look again.
                match self.ref_tip(repo, &job_ref) {
                    Ok(Some(tip)) if tip == head_sha => Ok(()),
                    observed => {
                        undo();
                        moved?;
                        observed?;
                        Err(GitError::Invalid("job branch moved during the update"))
                    }
                }
            })();
            let _ = self.git(repo, ["update-ref", "--no-deref", "-d", &staged, head_sha]);
            outcome.map(|()| true)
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
        let mgr = Self::standalone()?;
        mgr.fast_forward_job_branch(repo, mirror, job_branch, expected_tip, new_head)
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
        args.extend([
            "status".to_owned(),
            "--porcelain".to_owned(),
            "--untracked-files=all".to_owned(),
            "--ignore-submodules=none".to_owned(),
        ]);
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
        let _ = self.git(mirror, ["update-ref", "--no-deref", "-d", &staged, sha]);
        fetched
    }

    fn check_ref_state(
        &self,
        repo: &Path,
        name: &str,
        expected: Option<&str>,
        checkout: Option<&Path>,
        msgs: FastForwardMessages,
    ) -> Result<()> {
        if self.checked_out_worktree_for_branch(repo, name)?.as_deref() != checkout {
            return Err(GitError::Invalid(
                "branch checkout changed during fast-forward",
            ));
        }
        if self.ref_tip(repo, name)?.as_deref() != expected {
            return Err(GitError::Invalid(msgs.moved));
        }
        // --no-deref CAS must not replace a symbolic alias.
        if self
            .git(repo, ["symbolic-ref", "--quiet", name])?
            .status
            .code()
            != Some(1)
        {
            return Err(GitError::Invalid("target is not a direct branch ref"));
        }
        if let Some(path) = checkout {
            self.check_worktree_clean(path, &self.worktree_line_ending_args(path), msgs.dirty)?;
            if self.require(
                path,
                ["symbolic-ref", "--quiet", "HEAD"],
                "verify checkout branch",
            )? != name
                || Some(self.oid(path, "HEAD")?.as_str()) != expected
            {
                return Err(GitError::Invalid("checked-out branch or HEAD changed"));
            }
        }
        Ok(())
    }

    fn apply_fast_forward_ref(&self, target: FastForwardTarget<'_>) -> Result<()> {
        let old = (!target.expected_old_sha.bytes().all(|b| b == b'0'))
            .then_some(target.expected_old_sha);
        if self.ref_tip(target.repo, target.local_tmp)?.as_deref() != Some(target.new_head) {
            return Err(GitError::Invalid(
                "staged head differs from the reviewed commit",
            ));
        }
        let mut merge_args = target
            .checked_out_wt
            .map(|path| self.worktree_line_ending_args(path))
            .unwrap_or_default();
        self.check_ref_state(
            target.repo,
            target.dest_ref,
            old,
            target.checked_out_wt,
            target.msgs,
        )?;
        let (attempt, failure) = if let Some(wt_path) = target.checked_out_wt {
            merge_args.extend([
                "merge".to_owned(),
                "--ff-only".to_owned(),
                "--no-autostash".to_owned(),
                target.new_head.to_owned(),
            ]);
            (self.git(wt_path, merge_args), target.msgs.merge_failed)
        } else {
            (
                self.git(
                    target.repo,
                    [
                        "update-ref",
                        "--no-deref",
                        target.dest_ref,
                        target.new_head,
                        target.expected_old_sha,
                    ],
                ),
                target.msgs.cas_failed,
            )
        };
        if !attempt.as_ref().is_ok_and(|out| out.status.success()) {
            // A failed command may still have changed HEAD, the index or a ref.
            // Re-observe before reporting failure; never repair by resetting.
            self.check_ref_state(
                target.repo,
                target.dest_ref,
                old,
                target.checked_out_wt,
                target.msgs,
            )?;
            attempt?;
            return Err(GitError::Invalid(failure));
        }
        self.check_ref_state(
            target.repo,
            target.dest_ref,
            Some(target.new_head),
            target.checked_out_wt,
            FastForwardMessages {
                moved: target.msgs.mismatch,
                ..target.msgs
            },
        )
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
        self.verify_local_job_refs(repo, range, old_job, false)
    }

    /// Like [`Self::verify_local_job_delivery`], for a merge that is already
    /// recorded and whose cleanup may have deleted the job branch. An absent
    /// job branch is accepted only with the base branch at the approved commit;
    /// a job branch that still exists must be at that commit as well.
    pub fn verify_local_job_delivery_after_cleanup(
        &self,
        repo: &Path,
        range: LocalMerge<'_>,
        old_job: &str,
    ) -> Result<()> {
        self.verify_local_job_refs(repo, range, old_job, true)
    }

    fn verify_local_job_refs(
        &self,
        repo: &Path,
        range: LocalMerge<'_>,
        old_job: &str,
        job_may_be_absent: bool,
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
                let checkout = self.checked_out_worktree_for_branch(repo, &name)?;
                let deleted = job_may_be_absent
                    && branch == range.job_branch
                    && branch != range.base_branch
                    && self.ref_tip(repo, &name)?.is_none();
                self.check_ref_state(
                    repo,
                    &name,
                    (!deleted).then_some(range.head_sha),
                    checkout.as_deref(),
                    JOB_FF_MESSAGES,
                )?;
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

        // Reject dirty worktrees before staging. No temporary ref is needed
        // for such a refusal; after staging, preserve evidence on any drift.
        let job_wt = self.checked_out_clean_worktree(repo, &job_ref, JOB_FF_MESSAGES.dirty)?;
        let base_wt = self.checked_out_clean_worktree(repo, &base_ref, BASE_FF_MESSAGES.dirty)?;
        let local_tmp = format!("refs/polyclave-ff/{head_sha}");
        self.stage_commit_into_repo(repo, mirror, head_sha, &local_tmp)?;
        let outcome = (|| -> Result<()> {
            let job_tip = self.ref_tip(repo, &job_ref)?;
            let move_job = job_tip.as_deref() != Some(head_sha);
            if let Some(tip) = job_tip.as_deref().filter(|_| move_job) {
                self.verify_is_ancestor(
                    repo,
                    tip,
                    head_sha,
                    "job branch has diverged from the approved gate head",
                    "verify job branch ancestry",
                )?;
            }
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
            before_apply(job_tip.as_deref())?;
            // Precheck the *other* ref before touching the first; postcheck
            // again before advancing the second. Never roll back a partial FF.
            self.check_ref_state(
                repo,
                &base_ref,
                Some(expected_base_sha),
                base_wt.as_deref(),
                BASE_FF_MESSAGES,
            )?;
            if move_job {
                let old_job = job_tip.as_deref().unwrap_or(ZERO_OID);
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
            self.check_ref_state(
                repo,
                &job_ref,
                Some(head_sha),
                job_wt.as_deref(),
                JOB_FF_MESSAGES,
            )?;
            self.apply_fast_forward_ref(FastForwardTarget {
                repo,
                dest_ref: &base_ref,
                expected_old_sha: expected_base_sha,
                new_head: head_sha,
                checked_out_wt: base_wt.as_deref(),
                local_tmp: &local_tmp,
                msgs: BASE_FF_MESSAGES,
            })?;
            self.check_ref_state(
                repo,
                &job_ref,
                Some(head_sha),
                job_wt.as_deref(),
                JOB_FF_MESSAGES,
            )
        })();
        if outcome.is_ok() {
            let _ = self.git(
                repo,
                ["update-ref", "--no-deref", "-d", &local_tmp, head_sha],
            );
        }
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
        if outcome.is_ok() {
            let _ = self.git(
                repo,
                ["update-ref", "--no-deref", "-d", &local_tmp, new_head],
            );
        }
        outcome
    }

    fn checked_out_worktree_for_branch(
        &self,
        repo: &Path,
        branch_ref: &str,
    ) -> Result<Option<PathBuf>> {
        let output = self.git(repo, ["worktree", "list", "--porcelain", "-z"])?;
        if !output.status.success() {
            return Err(GitError::Command("list repository worktrees"));
        }
        let out = std::str::from_utf8(&output.stdout)
            .map_err(|_| GitError::Invalid("unreadable checkout path"))?;
        let mut current_path = None;
        let mut found = None;
        for field in out.split('\0') {
            if let Some(path) = field.strip_prefix("worktree ") {
                current_path = Some(Path::new(path));
            } else if let Some(branch) = field.strip_prefix("branch ") {
                if branch == branch_ref {
                    if found.is_some() {
                        return Err(GitError::Invalid("branch checked out more than once"));
                    }
                    let path = current_path.ok_or(GitError::Invalid("checkout path missing"))?;
                    found = Some(canonical_real_path(path)?);
                }
            } else if field.is_empty() {
                current_path = None;
            }
        }
        Ok(found)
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

    /// Only the temporary fixture's Git commands are intercepted. Inject an
    /// external edit at an actual command boundary, not a timing window.
    fn drift_fixture() -> (
        tempfile::TempDir,
        super::MirrorManager,
        std::path::PathBuf,
        std::path::PathBuf,
        String,
        String,
    ) {
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        let mgr = super::MirrorManager::new(temp.path()).unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let repo = polyclave_os::canonical_real_path(&repo).unwrap();
        let bare = temp.path().join("mirror.git");
        let git = |args: &[&str]| mgr.require(&repo, args, "fixture").unwrap();
        git(&["init", "-b", "main", "--template="]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
        git(&["commit", "--allow-empty", "-m", "base"]);
        let base = git(&["rev-parse", "HEAD"]);
        git(&["branch", "other"]);
        git(&["checkout", "-b", "candidate"]);
        fs::write(repo.join("file"), "reviewed\n").unwrap();
        git(&["add", "file"]);
        git(&["commit", "-m", "candidate"]);
        let head = git(&["rev-parse", "HEAD"]);
        git(&["checkout", "-b", "lead/job", "main"]);
        git(&["clone", "--bare", ".", bare.to_str().unwrap()]);
        let bare = polyclave_os::canonical_real_path(&bare).unwrap();
        (temp, mgr, repo, bare, base, head)
    }

    #[test]
    fn checked_out_drift_never_fast_forwards_a_sibling_at_the_same_old_sha() {
        use std::sync::atomic::{AtomicBool, Ordering};
        for linked in [false, true] {
            let (tmp, mgr, repo, bare, base, head) = drift_fixture();
            let external = super::MirrorManager::new(tmp.path()).unwrap();
            let checkout = if linked {
                mgr.require(&repo, ["checkout", "main"], "release job")
                    .unwrap();
                let path = tmp.path().join("linked wt");
                mgr.require(
                    &repo,
                    ["worktree", "add", path.to_str().unwrap(), "lead/job"],
                    "fixture link",
                )
                .unwrap();
                path
            } else {
                repo.clone()
            };
            let path = checkout.clone();
            let moved = AtomicBool::new(false);
            let injecting = mgr.with_git_output(move |mut cmd| {
                let status = cmd.get_args().any(|arg| arg == "status");
                let output = cmd.output()?;
                if status && !moved.swap(true, Ordering::SeqCst) {
                    external.require(&path, ["checkout", "other"], "external checkout")?;
                }
                Ok(output)
            });
            assert!(injecting
                .fast_forward_job_branch(&repo, &bare, "lead/job", &base, &head)
                .is_err());
            assert_eq!(
                mgr.require(&checkout, ["symbolic-ref", "HEAD"], "head")
                    .unwrap(),
                "refs/heads/other"
            );
            assert_eq!(mgr.oid(&repo, "other").unwrap(), base);
            assert_eq!(mgr.oid(&repo, "lead/job").unwrap(), base);
            assert!(!checkout.join("file").exists());
        }
    }

    #[test]
    fn checked_out_drift_after_success_stops_before_the_second_ref_and_preserves_work() {
        let (_tmp, mgr, repo, bare, base, head) = drift_fixture();
        let path = repo.clone();
        let injecting = mgr.with_git_output(move |mut cmd| {
            let merge = cmd.get_args().any(|arg| arg == "merge");
            let output = cmd.output()?;
            if merge && output.status.success() {
                std::fs::write(path.join("file"), "external edit\n")?;
            }
            Ok(output)
        });
        let result =
            injecting.merge_local_job_branch(&repo, &bare, "main", "lead/job", &base, &head);
        assert!(result.is_err(), "a successful Git exit is not sufficient");
        assert_eq!(mgr.oid(&repo, "lead/job").unwrap(), head);
        assert_eq!(mgr.oid(&repo, "main").unwrap(), base);
        assert_eq!(
            std::fs::read_to_string(repo.join("file")).unwrap(),
            "external edit\n"
        );
        assert_eq!(
            mgr.oid(&repo, &format!("refs/polyclave-ff/{head}"))
                .unwrap(),
            head
        );
    }

    #[test]
    fn delivery_without_a_job_branch_is_proven_only_after_cleanup_and_by_the_base() {
        use super::LocalMerge;
        let (_tmp, mgr, repo, bare, base, head) = drift_fixture();
        mgr.merge_local_job_branch(&repo, &bare, "main", "lead/job", &base, &head)
            .unwrap();
        let git = |args: &[&str]| {
            mgr.require(&repo, args.iter().copied(), "fixture").unwrap();
        };
        // Strict, and after cleanup.
        let verified = || {
            let range = || LocalMerge {
                base_branch: "main",
                job_branch: "lead/job",
                expected_base_sha: &base,
                head_sha: &head,
            };
            (
                mgr.verify_local_job_delivery(&repo, range(), &base).is_ok(),
                mgr.verify_local_job_delivery_after_cleanup(&repo, range(), &base)
                    .is_ok(),
            )
        };
        assert_eq!(verified(), (true, true));
        git(&["checkout", "--detach"]);
        git(&["branch", "-D", "lead/job"]);
        assert_eq!(verified(), (false, true));
        git(&["branch", "-f", "main", &base]);
        assert_eq!(verified(), (false, false), "base moved away");
        git(&["branch", "-f", "main", &head]);
        git(&["branch", "lead/job", &base]);
        assert_eq!(verified(), (false, false), "job at another commit");
        git(&["branch", "-D", "lead/job"]);
        git(&["symbolic-ref", "refs/heads/lead/job", "refs/heads/gone"]);
        assert_eq!(verified(), (false, false), "dangling alias is not absence");
    }

    #[test]
    fn checked_out_drift_shares_host_lock_across_linked_worktrees_only() {
        use super::MirrorManager;
        use std::sync::TryLockError;
        let (dir, mgr, repo, bare, base, head) = drift_fixture();
        let linked = dir.path().join("linked checkout");
        mgr.require(
            &repo,
            ["worktree", "add", linked.to_str().unwrap(), "other"],
            "linked checkout",
        )
        .unwrap();
        mgr.with_repo(&repo, |_| {
            let same = MirrorManager::reference_lock(&linked)?;
            assert!(matches!(same.try_lock(), Err(TryLockError::WouldBlock)));
            let separate = MirrorManager::reference_lock(&bare)?;
            assert!(separate.try_lock().is_ok());
            Ok(())
        })
        .unwrap();
        MirrorManager::fast_forward_job_branch_in_repo(&linked, &bare, "lead/job", &base, &head)
            .unwrap();
        assert_eq!(mgr.oid(&repo, "HEAD").unwrap(), head);
        assert_eq!(mgr.oid(&linked, "HEAD").unwrap(), base);
    }

    #[test]
    fn checked_out_drift_of_target_before_first_write_holds_both_branches() {
        use super::LocalMerge;
        let (_tmp, mgr, repo, bare, base, head) = drift_fixture();
        let range = LocalMerge {
            base_branch: "main",
            job_branch: "lead/job",
            expected_base_sha: &base,
            head_sha: &head,
        };
        let result = mgr.merge_local_job_branch_guarded(&repo, &bare, range, |_| {
            mgr.require(&repo, ["branch", "-m", "main", "moved"], "external rename")?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(mgr.oid(&repo, "moved").unwrap(), base);
        assert_eq!(mgr.oid(&repo, "lead/job").unwrap(), base);
        assert_eq!(mgr.ref_tip(&repo, "refs/heads/main").unwrap(), None);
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

    #[test]
    fn git_cancel_state_checks_owner_and_shutdown_only() {
        use super::GitCancelState;
        use std::{
            collections::HashMap,
            io,
            sync::{
                atomic::{AtomicBool, Ordering},
                Arc, Mutex,
            },
        };

        let state = GitCancelState::default();
        assert!(state.check(None).is_ok());
        assert!(state.check(Some("r1")).is_ok());

        let r1 = Arc::new(AtomicBool::new(false));
        let r2 = Arc::new(AtomicBool::new(true));
        let mut map = HashMap::new();
        map.insert("r1".to_owned(), r1.clone());
        map.insert("r2".to_owned(), r2);
        let active = Arc::new(Mutex::new(map));
        state.register_runs(Arc::downgrade(&active));

        assert!(state.check(None).is_ok());
        assert!(state.check(Some("r1")).is_ok());
        assert_eq!(
            state.check(Some("r2")).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );

        r1.store(true, Ordering::Release);
        assert_eq!(
            state.check(Some("r1")).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        // No-owner calls are unaffected by Run cancellation.
        assert!(state.check(None).is_ok());

        let shutdown = Arc::new(AtomicBool::new(false));
        state.register_shutdown(Arc::downgrade(&shutdown));
        assert!(state.check(None).is_ok());

        shutdown.store(true, Ordering::Release);
        assert_eq!(
            state.check(None).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(
            state.check(Some("r3")).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[cfg(unix)]
    #[test]
    fn mirror_git_has_no_wall_clock_limit_and_stops_on_run_cancel_or_shutdown() {
        use super::{GitError, MirrorManager};
        use crate::runs::RunManager;
        use polyclave_store::Store;
        use std::{
            collections::HashMap,
            fs::{self, OpenOptions},
            io::{self, Read, Write},
            os::unix::fs::PermissionsExt,
            process::Command,
            sync::{
                atomic::{AtomicBool, Ordering},
                mpsc, Arc, Mutex,
            },
            time::Duration,
        };

        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let mut mirror = MirrorManager::new(temp.path()).unwrap();
        let root = mirror.root.clone();
        let started_fifo = root.join("started.fifo");
        let hold_fifo = root.join("hold.fifo");
        for fifo in [&started_fifo, &hold_fifo] {
            assert!(Command::new("/usr/bin/mkfifo")
                .arg(fifo)
                .status()
                .unwrap()
                .success());
        }
        let mut started_rd = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&started_fifo)
            .unwrap();
        let mut hold_rw = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&hold_fifo)
            .unwrap();

        let wrapper = root.join("slow-git");
        fs::write(
            &wrapper,
            r#"#!/bin/sh
dir=${0%/*}
printf 'x' > "$dir/started.fifo"
read -r _line < "$dir/hold.fifo"
exit 0
"#,
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        mirror.git = wrapper;

        let mirror = Arc::new(mirror);
        let store = Store::open(temp.path().join("store.sqlite")).unwrap();
        let runs = RunManager::new(store, mirror.clone());

        let run_a_cancel = Arc::new(AtomicBool::new(false));
        let run_other_cancel = Arc::new(AtomicBool::new(false));
        let mut active_map = HashMap::new();
        active_map.insert("run-a".to_owned(), run_a_cancel.clone());
        active_map.insert("run-other".to_owned(), run_other_cancel.clone());
        let active = Arc::new(Mutex::new(active_map));
        mirror.register_run_cancels(Arc::downgrade(&active));

        // 1. Slow Run-owned call is NOT ended by elapsed time or another Run's cancellation,
        //    and succeeds when the slow git finishes.
        let (tx, rx) = mpsc::channel();
        let m1 = mirror.clone();
        let r1 = repo.clone();
        let t1 = std::thread::spawn(move || {
            let res = m1.with_run_scope("run-a", || m1.git(&r1, ["fetch"]));
            let _ = tx.send(res);
        });
        let mut byte = [0u8; 1];
        started_rd.read_exact(&mut byte).unwrap();
        run_other_cancel.store(true, Ordering::Release);
        assert!(
            matches!(
                rx.recv_timeout(Duration::from_millis(200)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "Run-owned mirror Git call must not be ended by time or unrelated Run cancellation"
        );
        writeln!(hold_rw, "release").unwrap();
        let out = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("released mirror Git call should finish")
            .expect("slow mirror Git call should succeed without cancellation");
        assert!(out.status.success());
        t1.join().unwrap();

        // 2. The same Run-owned call IS ended promptly when its owning Run is cancelled.
        let (tx, rx) = mpsc::channel();
        let m2 = mirror.clone();
        let r2 = repo.clone();
        let t2 = std::thread::spawn(move || {
            let res = m2.with_run_scope("run-a", || m2.git(&r2, ["fetch"]));
            let _ = tx.send(res);
        });
        started_rd.read_exact(&mut byte).unwrap();
        run_a_cancel.store(true, Ordering::Release);
        let err = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("cancelled Run mirror Git call must stop promptly")
            .unwrap_err();
        assert!(
            matches!(err, GitError::Io(ref e) if e.kind() == io::ErrorKind::Interrupted),
            "expected Interrupted on Run cancellation, got {err:?}"
        );
        t2.join().unwrap();

        // 3. No-owner call (e.g. first fetch/admission) is NOT ended by time or Run cancellation,
        //    and IS ended promptly on host shutdown.
        let (tx, rx) = mpsc::channel();
        let m3 = mirror.clone();
        let r3 = repo.clone();
        let t3 = std::thread::spawn(move || {
            let res = m3.git(&r3, ["fetch"]);
            let _ = tx.send(res);
        });
        started_rd.read_exact(&mut byte).unwrap();
        assert!(
            matches!(
                rx.recv_timeout(Duration::from_millis(200)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "no-owner mirror Git call must not be ended by time or Run cancellation"
        );
        runs.close_admission();
        let err = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("host shutdown must stop no-owner mirror Git call promptly")
            .unwrap_err();
        assert!(
            matches!(err, GitError::Io(ref e) if e.kind() == io::ErrorKind::Interrupted),
            "expected Interrupted on host shutdown, got {err:?}"
        );
        t3.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn turn_runner_cancel_aborts_in_flight_prepare_attempt_git() {
        use super::MirrorManager;
        use crate::{
            runner::{RunnerConfig, TurnRunner},
            runs::{RunManager, RunRequest},
        };
        use polyclave_proto::{RunStatus, TurnMode, Vendor};
        use polyclave_store::{Error, Store};
        use std::{
            fs::{self, OpenOptions},
            io::Read,
            os::unix::fs::PermissionsExt,
            process::Command,
            sync::mpsc,
            time::Duration,
        };

        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        fs::create_dir(&state).unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();

        let mut mirror = MirrorManager::new(&state).unwrap();
        let real_git = mirror.git.clone();
        let repo = polyclave_os::canonical_real_path(&repo).unwrap();
        mirror
            .require(&repo, ["init", "-b", "main", "--template="], "init")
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

        let root = mirror.root.clone();
        let started_fifo = root.join("checkout-started.fifo");
        let hold_fifo = root.join("checkout-hold.fifo");
        for fifo in [&started_fifo, &hold_fifo] {
            assert!(Command::new("/usr/bin/mkfifo")
                .arg(fifo)
                .status()
                .unwrap()
                .success());
        }
        let mut started_rd = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&started_fifo)
            .unwrap();
        let _hold_rw = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&hold_fifo)
            .unwrap();

        let wrapper = root.join("stall-checkout-git");
        fs::write(
            &wrapper,
            format!(
                r#"#!/bin/sh
for arg do
  if [ "$arg" = "checkout" ]; then
    dir=${{0%/*}}
    printf 'x' > "$dir/checkout-started.fifo"
    read -r _line < "$dir/checkout-hold.fifo"
    break
  fi
done
exec "{}" "$@"
"#,
                real_git.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        mirror.git = wrapper;

        let store = Store::open(state.join("store.sqlite")).unwrap();
        let repo_str = repo.to_string_lossy().into_owned();
        store
            .write(move |db| {
                db.execute(
                    "INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','Test','codex_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub',?1,'p','default','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                     VALUES('t1','hub',?1,'Test','{\"goal\":\"g\",\"allowed_paths\":[\"README.md\"]}','explicit_user',4,'active','now','now')",
                    [&repo_str],
                )?;
                Ok(())
            })
            .unwrap();

        let runs = RunManager::new(store, std::sync::Arc::new(mirror));
        let runner = TurnRunner::new(
            runs.clone(),
            &state,
            "host-test".into(),
            RunnerConfig {
                supervisor: state.join("never-run"),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: "unused".into(),
                claude: "unused".into(),
                worker_isolation: None,
            },
            |_, _| {},
        )
        .unwrap()
        .with_free_space_probe(|_| Ok(u64::MAX));

        let (run, _) = runs
            .accept(RunRequest {
                hub_session_id: "hub".into(),
                request_id: "req-1".into(),
                vendor: Vendor::Codex,
                model: None,
                reasoning_effort: None,
                repo_cwd: repo.clone(),
                instructions: "do work".into(),
                base_branch: "main".into(),
                ticket_id: Some("t1".into()),
                review_only: false,
            })
            .unwrap();

        let (tx, rx) = mpsc::channel();
        let start = runner.clone();
        let rid = run.id.clone();
        let job = std::thread::spawn(move || {
            let res = start.schedule(&rid, TurnMode::Start, "go".into());
            let _ = tx.send(res.map(|_| ()));
        });

        let mut byte = [0u8; 1];
        started_rd.read_exact(&mut byte).unwrap();
        runner.cancel(&run.id).unwrap();

        let err = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("cancelling Run must abort in-flight prepare_attempt Git call promptly")
            .unwrap_err();
        assert!(
            matches!(err, Error::Invalid(_)),
            "unexpected error: {err:?}"
        );
        job.join().unwrap();
        assert!(runner.wait_idle(Duration::from_secs(5)));
        assert_eq!(runs.get(&run.id).unwrap().status, RunStatus::Interrupted);
    }

    type ReplayFixture = (
        tempfile::TempDir,
        super::MirrorManager,
        std::path::PathBuf,
        std::path::PathBuf,
        [String; 4],
    );

    /// The mirror alone holds two commits on top of `fork`; `main` moved on by
    /// one unrelated commit. Returns fork, first, source and main.
    fn replay_fixture() -> ReplayFixture {
        replay_fixture_with(&[], &[])
    }

    /// [`replay_fixture`] with extra local Git settings for the user's
    /// repository and for the one that writes the source commits.
    fn replay_fixture_with(
        repo_config: &[(&str, &str)],
        source_config: &[(&str, &str)],
    ) -> ReplayFixture {
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        let mgr = super::MirrorManager::new(temp.path()).unwrap();
        let mut dirs = ["repo with space", "work", "mirror.git"].map(|name| {
            let path = temp.path().join(name);
            fs::create_dir(&path).unwrap();
            polyclave_os::canonical_real_path(&path).unwrap()
        });
        let [repo, work, mirror] = &mut dirs;
        let git = |dir: &std::path::Path, args: &[&str]| mgr.require(dir, args, "fixture").unwrap();
        let commit = |dir: &std::path::Path, file: &str, text: &str| {
            fs::write(dir.join(file), text).unwrap();
            git(dir, &["add", "."]);
            git(dir, &["commit", "-m", file]);
            git(dir, &["rev-parse", "HEAD"])
        };
        git(mirror, &["init", "--bare", "--template="]);
        for (dir, extra) in [(&*repo, repo_config), (&*work, source_config)] {
            git(dir, &["init", "-b", "main", "--template="]);
            for (key, value) in [
                ("core.autocrlf", "false"),
                ("user.name", "Test"),
                ("user.email", "test@example.invalid"),
            ]
            .iter()
            .chain(extra)
            {
                git(dir, &["config", key, value]);
            }
        }
        let fork = commit(repo, "shared", "base\n");
        git(work, &["fetch", repo.to_str().unwrap(), "main"]);
        git(work, &["reset", "--hard", &fork]);
        let first = commit(work, "one", "1\r\n");
        let source = commit(work, "two", "2\n");
        git(
            work,
            &["push", mirror.to_str().unwrap(), "HEAD:refs/heads/source"],
        );
        let main = commit(repo, "unrelated", "main\n");
        let [repo, _, mirror] = dirs;
        (temp, mgr, repo, mirror, [fork, first, source, main])
    }

    /// Every ref, plus anything a prepared branch could leave behind.
    fn residue(mgr: &super::MirrorManager, repo: &std::path::Path) -> (String, String, usize) {
        (
            mgr.require(repo, ["for-each-ref"], "refs").unwrap(),
            mgr.require(repo, ["status", "--porcelain"], "status")
                .unwrap(),
            std::fs::read_dir(mgr.root.join("commit-stage"))
                .unwrap()
                .count(),
        )
    }

    #[test]
    fn job_branch_replay_is_reproducible_and_changes_only_the_job_ref() {
        use super::JobBranchUpdate;
        let (_tmp, mgr, repo, mirror, [fork, first, source, main]) = replay_fixture();
        let commits = [first, source.clone()];
        let before = residue(&mgr, &repo);
        let scratch = mgr.job_branch_scratch(&repo, &mirror).unwrap();
        assert_eq!(
            mgr.job_source_fork_point(&scratch, &main, &source).unwrap(),
            fork
        );
        let head = mgr
            .replay_job_commits(&scratch, &main, &fork, &commits)
            .unwrap();
        let again = mgr.job_branch_scratch(&repo, &mirror).unwrap();
        assert_eq!(
            mgr.replay_job_commits(&again, &main, &fork, &commits)
                .unwrap(),
            head
        );
        drop(again);
        let update = JobBranchUpdate {
            base_branch: "main",
            base_sha: &main,
            job_branch: "lead/work",
            head_sha: &head,
        };
        let mut seen = None;
        assert!(mgr
            .publish_job_branch(
                &repo,
                &scratch,
                update,
                |tip| {
                    seen = Some(tip.map(str::to_owned));
                    Ok(())
                },
                || panic!("nothing to undo"),
            )
            .unwrap());
        assert_eq!(seen, Some(None));
        // The same head again is admitted but moves nothing.
        assert!(!mgr
            .publish_job_branch(&repo, &scratch, update, |_| Ok(()), || ())
            .unwrap());
        drop(scratch);
        assert_eq!(mgr.oid(&repo, "main").unwrap(), main);
        assert_eq!(
            super::MirrorManager::commit_range_hashes_in_dir(&repo, &main, &head)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            mgr.require(
                &repo,
                ["show", "-s", "--format=%an/%cn/%s", &head],
                "identity"
            )
            .unwrap(),
            "Test/Polyclave Hub/two"
        );
        // Bytes survive, including the carriage return.
        let blob = mgr.git(&repo, ["show", &format!("{head}:one")]).unwrap();
        assert_eq!(blob.stdout, b"1\r\n");
        mgr.require(
            &repo,
            ["update-ref", "-d", "refs/heads/lead/work"],
            "drop job",
        )
        .unwrap();
        assert_eq!(residue(&mgr, &repo), before);
    }

    /// Replays source commits with this committer twice and returns the
    /// committer of the new commits. All else about them must match the source.
    fn replayed_committer(
        repo_config: &[(&str, &str)],
        (name, email): (&str, &str),
    ) -> (String, ReplayFixture, super::JobBranchScratch, String) {
        let fixture = replay_fixture_with(
            repo_config,
            &[
                ("author.name", "Source Author"),
                ("author.email", "7+author@users.noreply.github.com"),
                ("committer.name", name),
                ("committer.email", email),
            ],
        );
        let (_, mgr, repo, mirror, [fork, first, source, main]) = &fixture;
        let commits = [first.clone(), source.clone()];
        let replay = || {
            let scratch = mgr.job_branch_scratch(repo, mirror).unwrap();
            let head = mgr
                .replay_job_commits(&scratch, main, fork, &commits)
                .unwrap();
            (scratch, head)
        };
        let (scratch, head) = replay();
        assert_eq!(replay().1, head, "the same replay gives the same SHA");
        let git = |args: &[&str]| {
            let out = mgr.git(scratch.path(), args).unwrap();
            assert!(out.status.success() && !out.stdout.is_empty(), "{args:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        let committer = "--format=%cn <%ce>";
        let replayed = [format!("{head}^"), head.clone()];
        for (old, new) in commits.iter().zip(&replayed) {
            // Author with date, commit time, message and the change itself.
            for format in ["--format=%an <%ae> %ad", "--format=%ct", "--format=%B"] {
                assert_eq!(
                    git(&["show", "-s", format, new]),
                    git(&["show", "-s", format, old])
                );
            }
            assert_eq!(
                git(&["diff", &format!("{new}^"), new, "--"]),
                git(&["diff", &format!("{old}^"), old, "--"])
            );
        }
        let identity = git(&["show", "-s", committer, &head]);
        assert_eq!(git(&["show", "-s", committer, &replayed[0]]), identity);
        (identity.trim_end().to_owned(), fixture, scratch, head)
    }

    const SOURCE_NOREPLY: (&str, &str) = ("Source Bot", "42+bot[bot]@users.noreply.github.com");
    const PERSONAL: (&str, &str) = ("Person", "person@example.com");
    const REPO_NOREPLY_ID: (&str, &str) = ("Repo Owner", "9+owner@users.noreply.github.com");
    const REPO_NOREPLY: [(&str, &str); 2] = [
        ("user.name", REPO_NOREPLY_ID.0),
        ("user.email", REPO_NOREPLY_ID.1),
    ];

    #[test]
    fn job_branch_replay_keeps_a_noreply_source_committer() {
        for (name, email) in [SOURCE_NOREPLY, ("GitHub", "noreply@github.com")] {
            let (identity, ..) = replayed_committer(&REPO_NOREPLY, (name, email));
            assert_eq!(identity, format!("{name} <{email}>"));
        }
    }

    #[test]
    fn job_branch_replay_never_writes_a_personal_committer_email() {
        let owner = "Repo Owner <9+owner@users.noreply.github.com>";
        let fallback = "Polyclave Hub <noreply@github.com>";
        // Git prefers `committer.*` to `user.*`, so a personal one there counts.
        let personal_repo = [
            REPO_NOREPLY[0],
            REPO_NOREPLY[1],
            ("committer.email", PERSONAL.1),
        ];
        for (repo, source, expected) in [
            (&REPO_NOREPLY[..], PERSONAL, owner),
            // The address may also hide in the name.
            (&REPO_NOREPLY[..], (PERSONAL.1, SOURCE_NOREPLY.1), owner),
            (&[][..], PERSONAL, fallback),
            (&personal_repo[..], PERSONAL, fallback),
        ] {
            let (identity, ..) = replayed_committer(repo, source);
            assert_eq!(identity, expected, "{source:?}");
        }
    }

    #[test]
    fn job_branch_committer_must_be_a_real_noreply_identity() {
        use super::noreply_identity;
        let (name, email) = super::FALLBACK_COMMITTER;
        for (name, email) in [SOURCE_NOREPLY, REPO_NOREPLY_ID, (name, email)] {
            let kept = Some((name.to_owned(), email.to_owned()));
            assert_eq!(noreply_identity(name, email), kept);
        }
        // Built here, since the scanner refuses lookalikes in this file as well.
        let (prefixed, suffixed) = (format!("other-{email}"), format!("{email}.example.com"));
        for email in [
            "",
            "hub@example.invalid",
            &prefixed,
            &suffixed,
            &email.to_uppercase(),
            "@users.noreply.github.com",
            "person@example.com@users.noreply.github.com",
            "person example@users.noreply.github.com",
        ] {
            assert_eq!(noreply_identity("Person", email), None, "{email}");
        }
        for name in ["", " ", "...", PERSONAL.1] {
            assert_eq!(noreply_identity(name, email), None, "{name}");
        }
    }

    /// The real scanner, which must pass before a push, judges the new commits.
    #[cfg(unix)]
    #[test]
    fn job_branch_replay_passes_the_privacy_scan() {
        let script =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/privacy-scan.sh");
        for committer in [SOURCE_NOREPLY, PERSONAL] {
            let (_, fixture, scratch, head) = replayed_committer(&[], committer);
            let [fork, _, source, main] = &fixture.4;
            let scan = |base: &str, head: &str| {
                std::process::Command::new("sh")
                    .arg(&script)
                    .args([base, head])
                    .current_dir(scratch.path())
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .output()
                    .unwrap()
            };
            let replay = scan(main, &head);
            let errors = String::from_utf8_lossy(&replay.stderr);
            assert!(replay.status.success(), "{errors}");
            assert!(String::from_utf8_lossy(&replay.stdout).contains("privacy-scan: clean"));
            // Control: the source range itself is judged by its own committer.
            let expected = i32::from(committer == PERSONAL);
            assert_eq!(scan(fork, source).status.code(), Some(expected));
        }
    }

    #[test]
    fn job_branch_replay_refuses_conflicts_gaps_and_contained_sources() {
        let (_tmp, mgr, repo, mirror, [fork, first, source, main]) = replay_fixture();
        let git = |args: &[&str]| mgr.require(&repo, args, "fixture").unwrap();
        std::fs::write(repo.join("two"), "other\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "conflicting main"]);
        let conflicting = git(&["rev-parse", "HEAD"]);
        std::fs::write(repo.join("one"), "1\r\n").unwrap();
        std::fs::remove_file(repo.join("two")).unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "same change as the first source commit"]);
        let redundant = git(&["rev-parse", "HEAD"]);
        let before = residue(&mgr, &repo);
        let scratch = mgr.job_branch_scratch(&repo, &mirror).unwrap();
        let replay = |base: &str, commits: &[String]| {
            let scratch = mgr.job_branch_scratch(&repo, &mirror).unwrap();
            mgr.replay_job_commits(&scratch, base, &fork, commits)
                .unwrap_err()
                .to_string()
        };
        let all = [first.clone(), source.clone()];
        assert!(replay(&conflicting, &all).contains("conflict with the base"));
        assert!(replay(&redundant, &all).contains("adds nothing"));
        // A gap in the range is not silently skipped.
        assert!(replay(&main, &all[1..]).contains("not linear"));
        for contained in [&fork, &main] {
            assert!(mgr
                .job_source_fork_point(&scratch, &main, contained)
                .unwrap_err()
                .to_string()
                .contains("no commits ahead"));
        }
        // A source that already descends from the base forks at the base.
        assert_eq!(
            mgr.job_source_fork_point(&scratch, &first, &source)
                .unwrap(),
            first
        );
        assert!(mgr
            .job_source_fork_point(&scratch, &main, &"d".repeat(40))
            .is_err());
        drop(scratch);
        assert_eq!(residue(&mgr, &repo), before);
    }

    #[test]
    fn job_branch_publish_refuses_moved_checked_out_and_unadmitted_targets() {
        use super::{GitError, JobBranchUpdate};
        use std::cell::Cell;
        let (tmp, mgr, repo, mirror, [fork, first, source, main]) = replay_fixture();
        let git = |args: &[&str]| mgr.require(&repo, args, "fixture").unwrap();
        let scratch = mgr.job_branch_scratch(&repo, &mirror).unwrap();
        let head = mgr
            .replay_job_commits(&scratch, &main, &fork, &[first, source])
            .unwrap();
        let update = JobBranchUpdate {
            base_branch: "main",
            base_sha: &main,
            job_branch: "lead/work",
            head_sha: &head,
        };
        git(&["branch", "lead/work", &fork]);
        let before = residue(&mgr, &repo);

        let refused = mgr.publish_job_branch(
            &repo,
            &scratch,
            update,
            |tip| {
                assert_eq!(tip, Some(fork.as_str()));
                Err(GitError::Invalid("foreign tip"))
            },
            || panic!("nothing was recorded"),
        );
        assert!(refused.unwrap_err().to_string().contains("foreign tip"));
        assert_eq!(residue(&mgr, &repo), before);

        // An external writer moves the ref between the admission and the swap.
        let undone = Cell::new(false);
        let external = super::MirrorManager::new(tmp.path()).unwrap();
        let moved = mgr.publish_job_branch(
            &repo,
            &scratch,
            update,
            |_| {
                external.require(
                    &repo,
                    ["update-ref", "refs/heads/lead/work", &main],
                    "external move",
                )?;
                Ok(())
            },
            || undone.set(true),
        );
        assert!(moved.is_err());
        assert!(undone.get(), "the record is taken back");
        assert_eq!(mgr.oid(&repo, "lead/work").unwrap(), main);
        git(&["update-ref", "refs/heads/lead/work", &fork]);
        assert_eq!(residue(&mgr, &repo), before);

        let publish = |update| {
            mgr.publish_job_branch(
                &repo,
                &scratch,
                update,
                |_| panic!("refused before admission"),
                || panic!("nothing was recorded"),
            )
            .unwrap_err()
            .to_string()
        };
        let linked = tmp.path().join("linked");
        git(&["worktree", "add", linked.to_str().unwrap(), "lead/work"]);
        assert!(publish(update).contains("checked out"));
        assert_eq!(mgr.oid(&linked, "HEAD").unwrap(), fork);
        git(&["worktree", "remove", linked.to_str().unwrap()]);

        git(&["symbolic-ref", "refs/heads/lead/alias", "refs/heads/main"]);
        assert!(publish(JobBranchUpdate {
            job_branch: "lead/alias",
            ..update
        })
        .contains("direct branch ref"));
        assert!(publish(JobBranchUpdate {
            job_branch: "main",
            ..update
        })
        .contains("lead/"));
        git(&["commit", "--allow-empty", "-m", "main moved"]);
        assert!(publish(update).contains("base branch moved"));
        assert_eq!(mgr.oid(&repo, "lead/work").unwrap(), fork);
    }
}
