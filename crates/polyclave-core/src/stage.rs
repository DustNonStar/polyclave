use crate::{
    mirror::{validate_oid, AttemptGit, MirrorManager},
    scope::{is_literal_path, parse_touched_paths, touched_paths_args, validate_touched_paths},
    GitError,
};
use polyclave_os::{cancellable_output, canonical_real_path, create_private_dir};
use std::{
    ffi::{OsStr, OsString},
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, GitError>;
const STAGING_TIMEOUT: Duration = Duration::from_secs(120);

struct CommitScratch(PathBuf);

impl Drop for CommitScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl MirrorManager {
    pub(crate) fn commit_stage_dir(&self, attempt: &AttemptGit) -> PathBuf {
        self.root.join("commit-stage").join(attempt.name())
    }

    pub(crate) fn has_commit_stage_dir(&self, attempt: &AttemptGit) -> bool {
        let path = self.commit_stage_dir(attempt);
        path.is_dir() && canonical_real_path(&path).is_ok_and(|real| real == path)
    }

    pub(crate) fn commit_and_stage(
        &self,
        attempt: &AttemptGit,
        from_sha: Option<&str>,
        message: &str,
        paths: Option<&[String]>,
        allowed_paths: &[String],
        can_publish: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<String> {
        if message.lines().any(|line| {
            line.split_once(':')
                .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case("Run-Id"))
        }) {
            return Err(GitError::Invalid("Run-Id is assigned by the host"));
        }
        if paths.is_some_and(|paths| {
            paths.is_empty() || paths.iter().any(|path| !is_literal_path(path))
        }) {
            return Err(GitError::Invalid("Expected literal Attempt-relative paths"));
        }

        self.with_repo(&attempt.run.repo, |repo| {
            let workspace = self.attempt_workspace(attempt);
            let stage_dir = self.commit_stage_dir(attempt);
            for path in [&workspace.cwd, &workspace.staging, &stage_dir] {
                if canonical_real_path(path)? != *path || !path.is_dir() {
                    return Err(GitError::Invalid("Attempt has no private staging boundary"));
                }
            }
            if !can_publish() {
                return Err(GitError::Invalid("Turn is no longer authorized to stage"));
            }
            let scratch = stage_dir.join(uuid::Uuid::new_v4().simple().to_string());
            create_private_dir(&scratch)?;
            let scratch = CommitScratch(scratch);
            let admin = &scratch.0;
            let output_dir = admin.clone();
            let deadline = Instant::now() + STAGING_TIMEOUT;
            let broker = self.with_git_output(move |command| {
                cancellable_output(command, &output_dir, || {
                    if !can_publish() {
                        Err(io::ErrorKind::Interrupted.into())
                    } else if Instant::now() >= deadline {
                        Err(io::ErrorKind::TimedOut.into())
                    } else {
                        Ok(())
                    }
                })
                .map_err(|error| {
                    if polyclave_os::is_stop_unconfirmed(&error) {
                        GitError::Io(error)
                    } else {
                        match error.kind() {
                            io::ErrorKind::Interrupted => {
                                GitError::Invalid("Turn is no longer authorized to stage")
                            }
                            io::ErrorKind::TimedOut => GitError::Invalid("Host staging timed out"),
                            _ => GitError::Io(error),
                        }
                    }
                })
            });
            broker.validate_run(&attempt.run, repo)?;
            broker.require(
                admin,
                ["init", "--bare", "--template="],
                "initialize host commit",
            )?;
            let base_ref = attempt.run.base_ref();
            broker.fetch(
                admin,
                &attempt.run.mirror,
                &format!("{base_ref}:{base_ref}"),
            )?;
            let target = attempt.full_ref();
            let staged = broker.staging_ref(&workspace.staging, &target)?;
            let parent = if let Some(sha) = &staged {
                broker.fetch(admin, &workspace.staging, &format!("{target}:{target}"))?;
                let mut candidate = attempt.clone();
                candidate.run.mirror = admin.clone();
                if broker.oid(admin, &target)? != *sha
                    || broker.branch_problem(&candidate, sha)?.is_some()
                {
                    return Err(GitError::Invalid("Invalid prior staged commit"));
                }
                sha
            } else if let Some(prior) = from_sha {
                validate_oid(prior)?;
                if attempt.number < 2 {
                    return Err(GitError::Invalid("Invalid revision base for first Attempt"));
                }
                let mut matched = false;
                for prev_no in (1..attempt.number).rev() {
                    let candidate = AttemptGit {
                        run: attempt.run.clone(),
                        number: prev_no,
                    };
                    let candidate_ref = candidate.full_ref();
                    match broker.fetch(
                        admin,
                        &attempt.run.mirror,
                        &format!("{candidate_ref}:refs/polyclave/revision"),
                    ) {
                        Ok(()) if broker.oid(admin, "refs/polyclave/revision")? == prior => {
                            matched = true;
                            break;
                        }
                        Err(err) if err.is_stop_unconfirmed() => return Err(err),
                        _ => {}
                    }
                }
                if !matched {
                    return Err(GitError::Invalid(
                        "No prior Attempt tip matches the revision base",
                    ));
                }
                let ancestor = broker.git(
                    admin,
                    ["merge-base", "--is-ancestor", &attempt.run.base, prior],
                )?;
                if ancestor.status.code() != Some(0) {
                    return Err(GitError::Invalid(
                        "The revision base is not descended from the Run baseline",
                    ));
                }
                prior
            } else {
                &attempt.run.base
            };

            // Use only the host-owned Git configuration and index. The Worker
            // checkout is a work tree for reading files, even with .git read-only.
            let git = |args: &[&OsStr]| {
                let prefix = [
                    OsStr::new("--git-dir"),
                    admin.as_os_str(),
                    OsStr::new("--work-tree"),
                    workspace.cwd.as_os_str(),
                ];
                broker.git(
                    &workspace.cwd,
                    prefix.into_iter().chain(args.iter().copied()),
                )
            };
            broker.require(
                admin,
                ["update-ref", "HEAD", parent],
                "set host commit parent",
            )?;
            if !git(&["read-tree", "HEAD"].map(OsStr::new))?
                .status
                .success()
            {
                return Err(GitError::Command("initialize host commit index"));
            }
            let mut add: Vec<&OsStr> = ["--literal-pathspecs", "add", "--all", "--"]
                .map(OsStr::new)
                .to_vec();
            if let Some(paths) = paths {
                add.extend(paths.iter().map(OsStr::new));
            } else {
                add.push(OsStr::new("."));
            }
            if !git(&add)?.status.success() {
                return Err(GitError::Command("stage Attempt changes"));
            }
            let changed = git(&["diff", "--cached", "--quiet", "--"].map(OsStr::new))?;
            let sha = match changed.status.code() {
                Some(0) => {
                    staged.ok_or(GitError::Invalid("No changes to commit in this Attempt"))?
                }
                Some(1) => {
                    let identity = |key| -> Result<String> {
                        let invalid = || GitError::Invalid("Repository git user.name and user.email must be configured before committing");
                        let output = match broker.git(&attempt.run.repo, ["config", "--get", key]) {
                            Ok(output) => output,
                            Err(err) if err.is_stop_unconfirmed() => return Err(err),
                            Err(_) => return Err(invalid()),
                        };
                        if !output.status.success() { return Err(invalid()); }
                        let value = String::from_utf8(output.stdout).map_err(|_| invalid())?;
                        let value = value.strip_suffix("\r\n").or_else(|| value.strip_suffix('\n')).unwrap_or(&value);
                        if value.trim().is_empty() || value.contains(['\r', '\n', '\0']) { return Err(invalid()); }
                        Ok(value.to_owned())
                    };
                    let name = format!("user.name={}", identity("user.name")?);
                    let email = format!("user.email={}", identity("user.email")?);
                    let trailer = format!("Run-Id: {}", attempt.run.id);
                    let args = [
                        "-c",
                        &name,
                        "-c",
                        &email,
                        "commit",
                        "--no-gpg-sign",
                        "--no-verify",
                        "--trailer",
                        &trailer,
                        "-m",
                        message,
                    ];
                    if !git(&args.map(OsStr::new))?.status.success() {
                        return Err(GitError::Command("commit Attempt changes"));
                    }
                    broker.oid(admin, "HEAD")?
                }
                _ => return Err(GitError::Command("inspect staged changes")),
            };
            validate_oid(&attempt.run.base)?;
            validate_oid(&sha)?;
            let range = format!("{}..{sha}", attempt.run.base);
            let changed_paths =
                parse_touched_paths(broker.git(admin, touched_paths_args(&range))?)?;
            if !validate_touched_paths(&changed_paths, allowed_paths).allowed {
                return Err(GitError::Invalid(
                    "Changes are outside the Ticket path scope",
                ));
            }
            let args: Vec<OsString> = ["push", "--no-verify", "--"]
                .map(OsString::from)
                .into_iter()
                .chain([
                    workspace.staging.as_os_str().to_owned(),
                    format!("{sha}:{target}").into(),
                ])
                .collect();
            broker.require(admin, args, "publish to Attempt staging")?;
            if broker.staging_ref(&workspace.staging, &target)?.as_deref() != Some(sha.as_str()) {
                return Err(GitError::Invalid(
                    "Attempt staging did not retain the committed SHA",
                ));
            }
            Ok(sha)
        })
    }
}
