use crate::{
    mirror::{ensure_real, validate_attempt, validate_oid, AttemptGit, MirrorManager},
    GitError,
};
use polyclave_os::{canonical_real_path, create_private_dir, resolve_cli_binary};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// Resolves the Polyclave cache directory for a given state root when no
/// explicit platform cache override was provided.
pub fn default_cache_dir_for_state(state: &Path) -> PathBuf {
    if let Some(val) = std::env::var_os("POLYCLAVE_CACHE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(val);
    }
    state.join("cache")
}

/// Root directory holding host-owned per-project shared Cargo `CARGO_TARGET_DIR` caches.
pub fn shared_cargo_target_root(cache_dir: &Path) -> PathBuf {
    cache_dir.join("cargo-target")
}

/// Returns the deterministic host-owned shared Cargo target directory for `project_root`
/// under `cache_dir` (never inside the user's checkout `target/`).
pub fn shared_cargo_target_dir(cache_dir: &Path, project_root: &Path) -> PathBuf {
    let canonical =
        canonical_real_path(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let slug: String = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    let slug = if slug.is_empty() { "repo" } else { &slug };
    shared_cargo_target_root(cache_dir).join(format!("{slug}-{hex}"))
}

/// Nearest existing ancestor of `path` so `statvfs`/`GetDiskFreeSpaceExW` works
/// even before a cache directory has been created.
pub fn existing_ancestor(path: &Path) -> &Path {
    for ancestor in path.ancestors() {
        if !ancestor.as_os_str().is_empty() && std::fs::symlink_metadata(ancestor).is_ok() {
            return ancestor;
        }
    }
    path
}

pub(crate) fn rename_dir_for_sweep(
    parent: &Path,
    name: &str,
    timestamp: u64,
) -> std::io::Result<bool> {
    use std::{fs, io};
    let path = parent.join(name);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() {
        remove_entry(&path, &meta)?;
    } else {
        let dest = parent.join(format!(".polyclave-swept-{name}-{timestamp}"));
        if fs::symlink_metadata(&dest).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "sweep destination exists",
            ));
        }
        fs::rename(&path, &dest)?;
    }
    Ok(true)
}

pub(crate) fn rename_build_caches(root: &Path, timestamp: u64) -> std::io::Result<bool> {
    if !std::fs::symlink_metadata(root)?.file_type().is_dir() {
        return Err(std::io::Error::other("worktree is not a directory"));
    }
    let mut changed = false;
    for name in ["target", "node_modules", "dist"] {
        if rename_dir_for_sweep(root, name, timestamp)? {
            changed = true;
        }
    }
    Ok(changed)
}

fn remove_entry(path: &Path, meta: &std::fs::Metadata) -> std::io::Result<()> {
    if meta.file_type().is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        // `is_symlink_dir` is an extension on Windows only; the trait has to be in scope
        // inside the branch that uses it.
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTypeExt;
            if meta.file_type().is_symlink_dir() {
                return std::fs::remove_dir(path);
            }
        }
        std::fs::remove_file(path)
    }
}

fn cache_bytes(path: &Path) -> std::io::Result<u64> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_dir() {
        let mut total = 0u64;
        for entry in std::fs::read_dir(path)? {
            total = total.saturating_add(cache_bytes(&entry?.path())?);
        }
        Ok(total)
    } else if meta.file_type().is_file() {
        Ok(meta.len())
    } else {
        Ok(0)
    }
}

pub(crate) fn remove_swept_caches(root: &Path) -> std::io::Result<(u64, bool)> {
    let mut bytes = 0u64;
    let mut removed = false;
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(".polyclave-swept-")
        {
            continue;
        }
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        let size = cache_bytes(&path)?;
        remove_entry(&path, &meta)?;
        bytes = bytes.saturating_add(size);
        removed = true;
    }
    Ok((bytes, removed))
}

#[cfg(test)]
fn sweep_worktree_caches(
    root: &Path,
    _immediate: bool,
    now: std::time::SystemTime,
) -> std::io::Result<u64> {
    let timestamp = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    rename_build_caches(root, timestamp)?;
    Ok(remove_swept_caches(root)?.0)
}

#[cfg(test)]
mod cache_sweep_tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    #[test]
    fn idle_worktree_removes_only_root_build_caches() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["target", "node_modules", "dist", "fixtures/dist"] {
            fs::create_dir_all(dir.path().join(name)).unwrap();
            fs::write(dir.path().join(name).join("data"), b"data").unwrap();
        }
        fs::write(dir.path().join("source"), b"source").unwrap();
        let future = SystemTime::now() + Duration::from_secs(7 * 3600);
        assert_eq!(
            sweep_worktree_caches(dir.path(), false, future).unwrap(),
            12
        );
        for name in ["target", "node_modules", "dist"] {
            assert!(!dir.path().join(name).exists());
        }
        assert!(dir.path().join("fixtures/dist/data").exists());
        assert!(dir.path().join("source").exists());
    }

    #[test]
    fn renamed_and_leftover_caches_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("target")).unwrap();
        fs::write(dir.path().join("target/data"), b"new").unwrap();
        fs::create_dir(dir.path().join(".polyclave-swept-dist-1")).unwrap();
        fs::write(dir.path().join(".polyclave-swept-dist-1/data"), b"old").unwrap();
        rename_build_caches(dir.path(), 2).unwrap();
        assert!(!dir.path().join("target").exists());
        assert!(dir.path().join(".polyclave-swept-target-2").exists());
        assert_eq!(remove_swept_caches(dir.path()).unwrap(), (6, true));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn cache_symlinks_do_not_delete_their_targets() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("worktree");
        let external = dir.path().join("external");
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(&external).unwrap();
        fs::write(external.join("keep"), b"safe").unwrap();
        symlink(&external, root.join("target/link")).unwrap();
        symlink(&external, root.join("node_modules")).unwrap();
        sweep_worktree_caches(&root, true, SystemTime::now()).unwrap();
        assert_eq!(fs::read(external.join("keep")).unwrap(), b"safe");
        assert!(!root.join("target").exists());
        assert!(fs::symlink_metadata(root.join("node_modules")).is_err());
    }
}

#[derive(Clone, Debug)]
pub struct Workspace {
    pub cwd: PathBuf,
    pub staging: PathBuf,
    pub branch: String,
}

impl MirrorManager {
    pub(crate) fn attempt_workspace(&self, a: &AttemptGit) -> Workspace {
        Workspace {
            cwd: self.root.join("worktrees").join(a.name()),
            staging: self.staging_path(a),
            branch: a.branch(),
        }
    }

    /// A standalone checkout has no shared writable Git metadata with either
    /// the owner's primary checkout or another Attempt.
    pub fn prepare_attempt(&self, a: &AttemptGit) -> Result<Workspace, GitError> {
        self.prepare_attempt_at(a, None)
    }

    /// A revision Attempt continues the previous Attempt's verified work instead
    /// of restarting from the Run's baseline. The Run's `base_sha` never moves,
    /// so the reviewed range still starts where it always did; only this
    /// Attempt's start commit differs.
    pub fn prepare_revision_attempt(
        &self,
        a: &AttemptGit,
        from: &str,
    ) -> Result<Workspace, GitError> {
        validate_oid(from)?;
        if a.number < 2 {
            return Err(GitError::Invalid("a revision needs an earlier Attempt"));
        }
        self.prepare_attempt_at(a, Some(from))
    }

    fn prepare_attempt_at(
        &self,
        a: &AttemptGit,
        from: Option<&str>,
    ) -> Result<Workspace, GitError> {
        self.with_repo(&a.run.repo, |repo| {
            self.validate_run(&a.run, repo)?;
            validate_attempt(a)?;
            let workspace = self.attempt_workspace(a);
            let Workspace {
                cwd,
                staging,
                branch,
            } = &workspace;
            create_private_dir(staging)?;
            self.require(
                staging,
                ["init", "--bare", "--template="],
                "init Attempt staging",
            )?;
            for key in ["receive.denyDeletes", "receive.denyNonFastForwards"] {
                self.require(
                    staging,
                    ["config", "--local", key, "true"],
                    "set staging policy",
                )?;
            }
            create_private_dir(cwd)?;
            self.require(cwd, ["init", "--template="], "init Attempt checkout")?;
            let base_ref = a.run.base_ref();
            self.fetch(
                cwd,
                &a.run.mirror,
                &format!("{base_ref}:refs/polyclave/base"),
            )?;
            if self.oid(cwd, "refs/polyclave/base")? != a.run.base {
                return Err(GitError::Invalid("checkout baseline differs from the Run"));
            }
            // A revision starts at the previous Attempt's verified SHA. It is
            // fetched by its own attempt ref, so the start commit must be
            // exactly what that ref serves - never a caller's loose SHA.
            let start = match from {
                Some(from) => {
                    let mut matched = false;
                    for prev_no in (1..a.number).rev() {
                        let candidate = AttemptGit {
                            run: a.run.clone(),
                            number: prev_no,
                        };
                        let candidate_ref = candidate.full_ref();
                        if self
                            .fetch(
                                cwd,
                                &a.run.mirror,
                                &format!("{candidate_ref}:refs/polyclave/revision"),
                            )
                            .is_ok()
                            && self.oid(cwd, "refs/polyclave/revision")? == from
                        {
                            matched = true;
                            break;
                        }
                    }
                    if !matched {
                        return Err(GitError::Invalid(
                            "no prior Attempt tip matches the revision base",
                        ));
                    }
                    let ancestor =
                        self.git(cwd, ["merge-base", "--is-ancestor", &a.run.base, from])?;
                    if ancestor.status.code() != Some(0) {
                        return Err(GitError::Invalid(
                            "the revision base is not descended from the Run baseline",
                        ));
                    }
                    from
                }
                None => &a.run.base,
            };
            self.require(
                cwd,
                ["checkout", "--no-recurse-submodules", "-b", branch, start],
                if from.is_some() {
                    "checkout revision base"
                } else {
                    "checkout immutable base"
                },
            )?;
            let args = [
                OsString::from("remote"),
                "add".into(),
                "polyclave-staging".into(),
                staging.as_os_str().to_owned(),
            ];
            self.require(cwd, args, "set the writable staging destination")?;
            ensure_real(cwd)?;
            ensure_real(staging)?;
            // A reservation made by older code could have a Worker-writable
            // Git configuration. Only freshly prepared staging is brokered.
            create_private_dir(&self.commit_stage_dir(a))?;
            Ok(workspace)
        })
    }
}

/// Manages disposable review worktrees detached at an exact `head_sha`.
pub struct WorktreeManager;

/// RAII guard for a detached review worktree that guarantees cleanup on drop.
pub struct DisposableReviewWorktree {
    mirror: PathBuf,
    git: PathBuf,
    parent_dir: PathBuf,
    worktree_dir: PathBuf,
}

impl DisposableReviewWorktree {
    pub fn path(&self) -> &Path {
        &self.worktree_dir
    }

    fn create(mirror: &Path, head_sha: &str) -> Result<Self, GitError> {
        ensure_real(mirror)?;
        validate_oid(head_sha)?;
        let mirror = canonical_real_path(mirror)?;
        let git = resolve_cli_binary(Path::new("git"))?;

        let commit_ref = format!("{head_sha}^{{commit}}");
        let resolved = run_git(&git, &mirror, ["rev-parse", "--verify", &commit_ref])?;
        if !resolved.status.success()
            || String::from_utf8_lossy(&resolved.stdout).trim() != head_sha
        {
            return Err(GitError::Invalid(
                "review head_sha does not resolve to a commit in mirror",
            ));
        }

        let parent_dir =
            std::env::temp_dir().join(format!("polyclave-review-{}", uuid::Uuid::new_v4()));
        create_private_dir(&parent_dir)?;
        let parent_dir = canonical_real_path(&parent_dir)?;
        let worktree_dir = parent_dir.join("wt");

        let guard = Self {
            mirror: mirror.clone(),
            git: git.clone(),
            parent_dir,
            worktree_dir: worktree_dir.clone(),
        };

        let wt_arg = worktree_dir.as_os_str();
        let add_args: [&OsStr; 4] = [
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("--detach"),
            wt_arg,
        ];
        let mut cmd_args = add_args.to_vec();
        cmd_args.push(OsStr::new(head_sha));
        let out = run_git(&git, &mirror, cmd_args)?;
        if !out.status.success() {
            return Err(GitError::Command("create disposable review worktree"));
        }

        let head = run_git(&git, &worktree_dir, ["rev-parse", "HEAD"])?;
        if !head.status.success() || String::from_utf8_lossy(&head.stdout).trim() != head_sha {
            return Err(GitError::Invalid(
                "disposable review worktree HEAD differs from head_sha",
            ));
        }

        Ok(guard)
    }
}

impl Drop for DisposableReviewWorktree {
    fn drop(&mut self) {
        let _ = run_git(
            &self.git,
            &self.mirror,
            [
                OsStr::new("worktree"),
                OsStr::new("remove"),
                OsStr::new("--force"),
                self.worktree_dir.as_os_str(),
            ],
        );
        let _ = run_git(&self.git, &self.mirror, ["worktree", "prune"]);
        let _ = std::fs::remove_dir_all(&self.parent_dir);
    }
}

impl WorktreeManager {
    /// Creates a detached worktree at exact `head_sha`, runs `f`, and guarantees
    /// worktree removal on exit, error, or panic.
    pub fn with_disposable_review_worktree<T, F>(
        mirror: &Path,
        head_sha: &str,
        f: F,
    ) -> Result<T, GitError>
    where
        F: FnOnce(&Path) -> Result<T, GitError>,
    {
        let wt = DisposableReviewWorktree::create(mirror, head_sha)?;
        f(wt.path())
    }

    /// Async variant of [`Self::with_disposable_review_worktree`].
    pub async fn with_disposable_review_worktree_async<T, Fut, F>(
        mirror: &Path,
        head_sha: &str,
        f: F,
    ) -> Result<T, GitError>
    where
        F: FnOnce(PathBuf) -> Fut,
        Fut: std::future::Future<Output = Result<T, GitError>>,
    {
        let wt = DisposableReviewWorktree::create(mirror, head_sha)?;
        f(wt.path().to_path_buf()).await
    }
}

fn run_git<I, S>(git: &Path, dir: &Path, args: I) -> Result<Output, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = Command::new(git);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .arg("-C")
        .arg(dir)
        .args(args);
    Ok(cmd.output()?)
}
