//! Native Git transport for publishing a single pinned commit to a ticket-owned
//! `lead/<job>` candidate branch on a trusted GitHub [`PublishTarget`].
//!
//! Deliberately separate from [`super::GitMirrorPusher`] (which uses
//! `--force-with-lease` for PR revise rounds): this transport never uses force
//! options, tags, project hooks, URL rewrites, submodule pushes, or arbitrary
//! refspecs. Every remote call runs inside an isolated bare scratch repository
//! pointing at the source repository's object store via `objects/info/alternates`
//! so project-local `.git/config`, hooks, and credential helpers are never loaded.

use super::{
    clean_git, is_full_oid, keychain_bot_token, TokenSource, GITHUB_BASE_URL,
    PUBLISH_CREDENTIAL_HELPER, PUBLISH_TOKEN_ENV,
};
use crate::{
    publish_origin::{github_slug, PublishTarget},
    scm::{valid_branch_name, BoxFuture, SecretToken},
};
use polyclave_os::{
    cancellable_output, canonical_real_path, create_private_dir, resolve_cli_binary,
};
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// The only remote baseline branch recognized by candidate publishing.
pub const REMOTE_MAIN_REF: &str = "refs/heads/main";

/// Default per-subprocess wall-clock timeout.
pub const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// Default per-stream stdout/stderr byte limit for each Git subprocess.
pub const DEFAULT_MAX_OUTPUT_BYTES: u64 = 256 * 1024;

const MAX_LEAD_BRANCH_BYTES: usize = 200;
const SCRATCH_DIR_ATTEMPTS: usize = 16;
const PRE_PUSH_EXPECTED_REF_ENV: &str = "POLYCLAVE_CANDIDATE_EXPECTED_REF";
const PRE_PUSH_EXPECTED_OID_ENV: &str = "POLYCLAVE_CANDIDATE_EXPECTED_OID";
const PRE_PUSH_MARKER_ENV: &str = "POLYCLAVE_CANDIDATE_HOOK_MARKER";
// Constant POSIX sh hook (builtins only, LF endings, no interpolated input).
// Allows only a single exact create-only update to the expected lead ref with
// an all-zero advertised remote old OID; fails closed on every anomaly.
const CREATE_ONLY_PRE_PUSH_HOOK: &str = "\
#!/bin/sh
set -eu
zero_oid='0000000000000000000000000000000000000000'
expected_ref=\"${POLYCLAVE_CANDIDATE_EXPECTED_REF:-}\"
expected_oid=\"${POLYCLAVE_CANDIDATE_EXPECTED_OID:-}\"
marker=\"${POLYCLAVE_CANDIDATE_HOOK_MARKER:-}\"
[ -n \"$expected_ref\" ] || exit 1
[ \"${#expected_oid}\" -eq 40 ] || exit 1
[ \"$expected_oid\" != \"$zero_oid\" ] || exit 1
case \"$expected_oid\" in
  *[!0-9a-f]*) exit 1 ;;
esac
case \"$expected_ref\" in
  refs/heads/lead/?*) ;;
  *) exit 1 ;;
esac
[ -n \"$marker\" ] || exit 1
expected_line=\"$expected_oid $expected_oid $expected_ref $zero_oid\"
count=0
line=''
while IFS= read -r line; do
  [ \"$line\" = \"$expected_line\" ] || exit 1
  count=$((count + 1))
  [ \"$count\" -eq 1 ] || exit 1
done
[ -z \"$line\" ] || exit 1
[ \"$count\" -eq 1 ] || exit 1
[ ! -e \"$marker\" ] || exit 1
echo allow > \"$marker\" || exit 1
exit 0
";

static SCRATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Verified remote tips observed via `git ls-remote --refs`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateRemoteTips {
    pub main_sha: Option<String>,
    pub candidate_sha: Option<String>,
}

/// Request to publish one exact pinned commit to `refs/heads/<lead_branch>`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidatePushRequest {
    pub target: PublishTarget,
    pub repo_path: PathBuf,
    pub lead_branch: String,
    pub expected_sha: String,
    pub expected_base_sha: String,
}

/// How a confirmed candidate publish succeeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidatePushStatus {
    /// Preflight saw no candidate ref; native `git push` created it and
    /// read-back confirmed exact remote `main` and candidate tips.
    Pushed,
    /// Preflight already saw matching remote `main` and candidate tips, so
    /// no `git push` was spawned.
    AlreadyPublished,
    /// A `git push` was attempted without a clean new-branch confirmation
    /// (for example lost acknowledgement, timeout, or concurrent same-SHA
    /// create/fast-forward), and read-back confirmed exact expected tips.
    Reconciled,
}

/// Confirmed outcome returned only after read-back verified exact remote
/// `main` and candidate tips match the request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidatePushOutcome {
    pub status: CandidatePushStatus,
    pub repo_slug: String,
    pub lead_branch: String,
    pub candidate_ref: String,
    pub remote_main_sha: String,
    pub remote_candidate_sha: String,
    pub push_attempted: bool,
}

/// Sanitized failure classification for candidate publish operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidatePushErrorKind {
    InvalidInput,
    CredentialUnavailable,
    LocalCommitMissing,
    LocalAncestryInvalid,
    BaselineMissing,
    BaselineMismatch,
    CandidateConflict,
    PushRejected,
    PostPushMismatch,
    AmbiguousTransport,
    TransportUnavailable,
    ProtocolError,
    TimedOut,
    OutputLimitExceeded,
}

/// Sanitized error that never embeds credentials, URLs, local paths, or raw
/// Git stdout/stderr.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidatePushError {
    pub kind: CandidatePushErrorKind,
    pub reason: &'static str,
    /// True once a `git push` subprocess may have been spawned. Callers must
    /// reconcile remote state before retrying when true.
    pub push_attempted: bool,
    /// Best-effort remote tips returned by `ls-remote --refs`, if observed.
    pub observed_tips: Option<CandidateRemoteTips>,
}

impl CandidatePushError {
    fn preflight(kind: CandidatePushErrorKind, reason: &'static str) -> Self {
        Self {
            kind,
            reason,
            push_attempted: false,
            observed_tips: None,
        }
    }

    fn preflight_with_tips(
        kind: CandidatePushErrorKind,
        reason: &'static str,
        tips: CandidateRemoteTips,
    ) -> Self {
        Self {
            kind,
            reason,
            push_attempted: false,
            observed_tips: Some(tips),
        }
    }

    fn after_push(
        kind: CandidatePushErrorKind,
        reason: &'static str,
        tips: Option<CandidateRemoteTips>,
    ) -> Self {
        Self {
            kind,
            reason,
            push_attempted: true,
            observed_tips: tips,
        }
    }
}

impl fmt::Display for CandidatePushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for CandidatePushError {}

/// Host callback invoked after remote preflight (`ls-remote`) validates baseline
/// and candidate state, immediately before returning `AlreadyPublished` or
/// spawning `git push`. Returning `Err` aborts with `push_attempted: false`.
pub type BeforeSendCheck =
    Arc<dyn Fn() -> std::result::Result<(), CandidatePushError> + Send + Sync>;

/// Trait seam for host-level gating and isolated router tests.
pub trait CandidatePusher: Send + Sync {
    fn read_remote_tips<'a>(
        &'a self,
        target: &'a PublishTarget,
        repo_path: &'a Path,
        lead_branch: &'a str,
    ) -> BoxFuture<'a, std::result::Result<CandidateRemoteTips, CandidatePushError>>;

    fn push_candidate<'a>(
        &'a self,
        req: CandidatePushRequest,
    ) -> BoxFuture<'a, std::result::Result<CandidatePushOutcome, CandidatePushError>>;

    fn push_candidate_guarded<'a>(
        &'a self,
        req: CandidatePushRequest,
        before_send: BeforeSendCheck,
    ) -> BoxFuture<'a, std::result::Result<CandidatePushOutcome, CandidatePushError>>;
}

/// Validates that `oid` is an exact 40-character lowercase hex SHA-1 object ID.
pub fn is_full_commit_oid(oid: &str) -> bool {
    is_full_oid(oid)
}

/// Validates a trusted GitHub [`PublishTarget`] slug against `owner/repo` syntax.
pub fn validate_publish_target(target: &PublishTarget) -> std::result::Result<(), &'static str> {
    let slug = target.repo_slug();
    if slug.is_empty() || slug.len() > 201 || slug.to_ascii_lowercase().ends_with(".git") {
        return Err("publish target slug is invalid");
    }
    let probe = format!("https://github.com/{slug}");
    let Some((owner, repo)) = github_slug(&probe) else {
        return Err("publish target slug is invalid");
    };
    if format!("{owner}/{repo}") != slug {
        return Err("publish target slug is invalid");
    }
    Ok(())
}

/// Validates a short `lead/<job>` branch name before invoking Git.
pub fn validate_lead_branch(branch: &str) -> std::result::Result<(), &'static str> {
    if branch.is_empty() || branch != branch.trim() || branch.len() > MAX_LEAD_BRANCH_BYTES {
        return Err("lead_branch must be a non-empty short lead/<job> branch name");
    }
    if branch.starts_with("refs/") {
        return Err("lead_branch must be a short lead/<job> name without refs/heads/");
    }
    let Some(suffix) = branch.strip_prefix("lead/") else {
        return Err("lead_branch must start with lead/");
    };
    if suffix.is_empty() || branch.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("lead_branch must have lead/<job> form");
    }
    if !valid_branch_name(branch) {
        return Err("lead_branch is not a valid Git branch name");
    }
    Ok(())
}

/// Native Git transport for candidate-only pushes to `https://github.com/<owner>/<repo>.git`.
///
/// The source repository's own `.git/config`, hooks, remotes, and credential
/// helpers are never consulted when speaking to the remote.
#[derive(Clone)]
pub struct CandidateGitPusher {
    base_url: String,
    token: TokenSource,
    git: Option<PathBuf>,
    timeout: Duration,
    max_output_bytes: u64,
    allow_local_file_protocol: bool,
}

impl fmt::Debug for CandidateGitPusher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CandidateGitPusher")
            .field("protocol", &self.allowed_protocol())
            .field("timeout", &self.timeout)
            .field("max_output_bytes", &self.max_output_bytes)
            .finish_non_exhaustive()
    }
}

impl Default for CandidateGitPusher {
    fn default() -> Self {
        Self {
            base_url: GITHUB_BASE_URL.to_owned(),
            token: Arc::new(keychain_bot_token),
            git: None,
            timeout: DEFAULT_COMMAND_TIMEOUT,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            allow_local_file_protocol: false,
        }
    }
}

impl CandidateGitPusher {
    /// Builds a local `file://` pusher rooted at `base` for isolated scratch tests.
    #[cfg(test)]
    pub(crate) fn with_local_base(base: &Path) -> Self {
        let normalized = canonical_real_path(base).unwrap_or_else(|_| base.to_path_buf());
        let mut path = normalized.to_string_lossy().replace('\\', "/");
        if !path.ends_with('/') {
            path.push('/');
        }
        let encoded = percent_encode_file_url_path(&path);
        let base_url = if encoded.starts_with('/') {
            format!("file://{encoded}")
        } else {
            format!("file:///{encoded}")
        };
        Self {
            base_url,
            token: Arc::new(|| Ok(SecretToken::new("test-only-token"))),
            git: None,
            timeout: DEFAULT_COMMAND_TIMEOUT,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            allow_local_file_protocol: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_token(mut self, token: &'static str) -> Self {
        self.token = Arc::new(move || Ok(SecretToken::new(token)));
        self
    }

    #[cfg(test)]
    pub(crate) fn with_git_binary(mut self, git: PathBuf) -> Self {
        self.git = Some(git);
        self
    }

    #[cfg(all(test, unix))]
    pub(crate) fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_max_output_bytes(mut self, max_bytes: u64) -> Self {
        self.max_output_bytes = max_bytes;
        self
    }

    /// Returns the single allowed Git transport protocol for this pusher.
    pub fn allowed_protocol(&self) -> &'static str {
        if self.allow_local_file_protocol && self.base_url.starts_with("file://") {
            "file"
        } else {
            "https"
        }
    }

    /// Builds the canonical remote URL for a validated [`PublishTarget`].
    pub fn remote_url(
        &self,
        target: &PublishTarget,
    ) -> std::result::Result<String, CandidatePushError> {
        validate_publish_target(target).map_err(|msg| {
            CandidatePushError::preflight(CandidatePushErrorKind::InvalidInput, msg)
        })?;
        let url = format!("{}{}.git", self.base_url, target.repo_slug());
        if self.allowed_protocol() == "https" && !url.starts_with("https://github.com/") {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::InvalidInput,
                "remote destination must be a GitHub HTTPS repository URL",
            ));
        }
        Ok(url)
    }

    /// Reads remote `refs/heads/main` and `refs/heads/<lead_branch>` tips.
    pub fn read_remote_tips_blocking(
        &self,
        target: &PublishTarget,
        repo_path: &Path,
        lead_branch: &str,
    ) -> std::result::Result<CandidateRemoteTips, CandidatePushError> {
        let url = self.remote_url(target)?;
        validate_lead_branch(lead_branch).map_err(|msg| {
            CandidatePushError::preflight(CandidatePushErrorKind::InvalidInput, msg)
        })?;
        let token = self.load_and_validate_token()?;
        let repo_canon = canonical_repo_dir(repo_path)?;
        let (git_exe, git_dir) = resolve_trusted_git(&repo_canon, self.git.as_deref())?;
        let scratch = ScratchDir::create()?;
        let bare = prepare_isolated_bare_repo(&git_exe, &git_dir, &repo_canon, &scratch, self)?;
        let dest_ref = format!("refs/heads/{lead_branch}");
        check_ref_format(&git_exe, &git_dir, &bare, &scratch, &dest_ref, self)?;
        read_remote_tips_in_bare(
            &git_exe,
            &git_dir,
            &bare,
            &scratch,
            self.allowed_protocol(),
            &token,
            &url,
            &dest_ref,
            self.timeout,
            self.max_output_bytes,
        )
    }

    /// Publishes the pinned commit to `refs/heads/<lead_branch>` without force
    /// options and verifies exact remote `main` and candidate tips via read-back.
    pub fn push_candidate_blocking(
        &self,
        req: &CandidatePushRequest,
    ) -> std::result::Result<CandidatePushOutcome, CandidatePushError> {
        self.push_candidate_guarded_blocking(req, None)
    }

    /// Same as [`Self::push_candidate_blocking`], invoking `before_send` right
    /// after remote preflight (`ls-remote`) confirms baseline and candidate
    /// state, and strictly before returning `AlreadyPublished` or spawning
    /// `git push`.
    pub fn push_candidate_guarded_blocking(
        &self,
        req: &CandidatePushRequest,
        before_send: Option<&dyn Fn() -> std::result::Result<(), CandidatePushError>>,
    ) -> std::result::Result<CandidatePushOutcome, CandidatePushError> {
        let url = self.remote_url(&req.target)?;
        validate_lead_branch(&req.lead_branch).map_err(|msg| {
            CandidatePushError::preflight(CandidatePushErrorKind::InvalidInput, msg)
        })?;
        if !is_full_oid(&req.expected_sha) {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::InvalidInput,
                "expected_sha must be a 40-character lowercase hex commit SHA",
            ));
        }
        if !is_full_oid(&req.expected_base_sha) {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::InvalidInput,
                "expected_base_sha must be a 40-character lowercase hex commit SHA",
            ));
        }
        if req.expected_sha == req.expected_base_sha {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::InvalidInput,
                "candidate commit matches baseline commit (empty range)",
            ));
        }

        let token = self.load_and_validate_token()?;
        let repo_canon = canonical_repo_dir(&req.repo_path)?;
        let (git_exe, git_dir) = resolve_trusted_git(&repo_canon, self.git.as_deref())?;
        let scratch = ScratchDir::create()?;
        let bare = prepare_isolated_bare_repo(&git_exe, &git_dir, &repo_canon, &scratch, self)?;
        let dest_ref = format!("refs/heads/{}", req.lead_branch);
        check_ref_format(&git_exe, &git_dir, &bare, &scratch, &dest_ref, self)?;
        verify_local_commit_and_ancestry(
            &git_exe,
            &git_dir,
            &bare,
            &scratch,
            &req.expected_base_sha,
            &req.expected_sha,
            self,
        )?;

        let protocol = self.allowed_protocol();
        let preflight = read_remote_tips_in_bare(
            &git_exe,
            &git_dir,
            &bare,
            &scratch,
            protocol,
            &token,
            &url,
            &dest_ref,
            self.timeout,
            self.max_output_bytes,
        )?;

        match preflight.main_sha.as_deref() {
            None => {
                return Err(CandidatePushError::preflight_with_tips(
                    CandidatePushErrorKind::BaselineMissing,
                    "remote main branch does not exist",
                    preflight,
                ));
            }
            Some(remote_main) if remote_main != req.expected_base_sha => {
                return Err(CandidatePushError::preflight_with_tips(
                    CandidatePushErrorKind::BaselineMismatch,
                    "remote main branch does not match expected baseline",
                    preflight,
                ));
            }
            Some(_) => {}
        }

        if let Some(remote_candidate) = preflight.candidate_sha.as_deref() {
            if remote_candidate == req.expected_sha {
                if let Some(check) = before_send {
                    check().map_err(|mut err| {
                        err.push_attempted = false;
                        err
                    })?;
                }
                return Ok(CandidatePushOutcome {
                    status: CandidatePushStatus::AlreadyPublished,
                    repo_slug: req.target.repo_slug().to_owned(),
                    lead_branch: req.lead_branch.clone(),
                    candidate_ref: dest_ref,
                    remote_main_sha: req.expected_base_sha.clone(),
                    remote_candidate_sha: req.expected_sha.clone(),
                    push_attempted: false,
                });
            }
            return Err(CandidatePushError::preflight_with_tips(
                CandidatePushErrorKind::CandidateConflict,
                "remote candidate branch already exists at a different commit",
                preflight,
            ));
        }

        if let Some(check) = before_send {
            check().map_err(|mut err| {
                err.push_attempted = false;
                err
            })?;
        }

        let (marker_path, marker_arg) = scratch.next_hook_marker()?;
        let push_result = run_native_push(
            &git_exe,
            &git_dir,
            &bare,
            &scratch,
            protocol,
            &token,
            &url,
            &req.expected_sha,
            &dest_ref,
            &marker_path,
            &marker_arg,
            self.timeout,
            self.max_output_bytes,
        );

        let observed = read_remote_tips_in_bare(
            &git_exe,
            &git_dir,
            &bare,
            &scratch,
            protocol,
            &token,
            &url,
            &dest_ref,
            self.timeout,
            self.max_output_bytes,
        )
        .map_err(|_| {
            CandidatePushError::after_push(
                CandidatePushErrorKind::AmbiguousTransport,
                "push outcome could not be confirmed by remote read-back",
                None,
            )
        })?;

        classify_post_push(req, &dest_ref, push_result, observed)
    }

    fn load_and_validate_token(&self) -> std::result::Result<SecretToken, CandidatePushError> {
        let token = (self.token)().map_err(|_| {
            CandidatePushError::preflight(
                CandidatePushErrorKind::CredentialUnavailable,
                "publish credential is unavailable",
            )
        })?;
        let raw = token.expose();
        if raw.is_empty() || raw.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::CredentialUnavailable,
                "publish credential is invalid",
            ));
        }
        Ok(token)
    }
}

impl CandidatePusher for CandidateGitPusher {
    fn read_remote_tips<'a>(
        &'a self,
        target: &'a PublishTarget,
        repo_path: &'a Path,
        lead_branch: &'a str,
    ) -> BoxFuture<'a, std::result::Result<CandidateRemoteTips, CandidatePushError>> {
        let pusher = self.clone();
        let target = target.clone();
        let repo_path = repo_path.to_path_buf();
        let lead_branch = lead_branch.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                pusher.read_remote_tips_blocking(&target, &repo_path, &lead_branch)
            })
            .await
            .map_err(|_| {
                CandidatePushError::preflight(
                    CandidatePushErrorKind::TransportUnavailable,
                    "remote tip read task terminated unexpectedly",
                )
            })?
        })
    }

    fn push_candidate<'a>(
        &'a self,
        req: CandidatePushRequest,
    ) -> BoxFuture<'a, std::result::Result<CandidatePushOutcome, CandidatePushError>> {
        let pusher = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || pusher.push_candidate_blocking(&req))
                .await
                .map_err(|_| {
                    CandidatePushError::after_push(
                        CandidatePushErrorKind::AmbiguousTransport,
                        "candidate push task terminated unexpectedly",
                        None,
                    )
                })?
        })
    }

    fn push_candidate_guarded<'a>(
        &'a self,
        req: CandidatePushRequest,
        before_send: BeforeSendCheck,
    ) -> BoxFuture<'a, std::result::Result<CandidatePushOutcome, CandidatePushError>> {
        let pusher = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                pusher.push_candidate_guarded_blocking(&req, Some(before_send.as_ref()))
            })
            .await
            .map_err(|_| {
                CandidatePushError::after_push(
                    CandidatePushErrorKind::AmbiguousTransport,
                    "candidate push task terminated unexpectedly",
                    None,
                )
            })?
        })
    }
}

struct ScratchDir {
    root: PathBuf,
    empty_hooks_arg: String,
    push_hooks_arg: String,
    home: PathBuf,
    tmp: PathBuf,
    bare: PathBuf,
    seq: AtomicU64,
}

impl ScratchDir {
    fn create() -> std::result::Result<Self, CandidatePushError> {
        let parent = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut root = None;
        for _ in 0..SCRATCH_DIR_ATTEMPTS {
            let n = SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!("polyclave-cand-push-{pid}-{nanos}-{n}"));
            match create_private_dir(&candidate) {
                Ok(()) => {
                    root = Some(candidate);
                    break;
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
        }
        let Some(raw_root) = root else {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::TransportUnavailable,
                "could not create private scratch directory",
            ));
        };
        let root = canonical_real_path(&raw_root).map_err(|_| {
            let _ = fs::remove_dir_all(&raw_root);
            CandidatePushError::preflight(
                CandidatePushErrorKind::TransportUnavailable,
                "could not canonicalize private scratch directory",
            )
        })?;
        let empty_hooks = root.join("empty-hooks");
        let push_hooks = root.join("push-hooks");
        let home = root.join("home");
        let tmp = root.join("tmp");
        let bare = root.join("bare");
        for dir in [&empty_hooks, &push_hooks, &home, &tmp, &bare] {
            if create_private_dir(dir).is_err() {
                let _ = fs::remove_dir_all(&root);
                return Err(CandidatePushError::preflight(
                    CandidatePushErrorKind::TransportUnavailable,
                    "could not initialize private scratch directory",
                ));
            }
        }
        let empty_hooks_arg = match git_path_arg(&empty_hooks) {
            Ok(arg) => arg,
            Err(err) => {
                let _ = fs::remove_dir_all(&root);
                return Err(err);
            }
        };
        let push_hooks_arg = match git_path_arg(&push_hooks) {
            Ok(arg) => arg,
            Err(err) => {
                let _ = fs::remove_dir_all(&root);
                return Err(err);
            }
        };
        if write_pre_push_hook(&push_hooks.join("pre-push")).is_err() {
            let _ = fs::remove_dir_all(&root);
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::TransportUnavailable,
                "could not install private create-only pre-push hook",
            ));
        }
        Ok(Self {
            root,
            empty_hooks_arg,
            push_hooks_arg,
            home,
            tmp,
            bare,
            seq: AtomicU64::new(0),
        })
    }

    fn next_cmd_dir(&self) -> std::result::Result<PathBuf, CandidatePushError> {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let dir = self.root.join(format!("cmd-{n}"));
        create_private_dir(&dir).map_err(|_| {
            CandidatePushError::preflight(
                CandidatePushErrorKind::TransportUnavailable,
                "could not create command scratch directory",
            )
        })?;
        Ok(dir)
    }

    fn next_hook_marker(&self) -> std::result::Result<(PathBuf, String), CandidatePushError> {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let path = self.root.join(format!("pre-push-allowed-{n}"));
        match fs::symlink_metadata(&path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            _ => {
                return Err(CandidatePushError::preflight(
                    CandidatePushErrorKind::TransportUnavailable,
                    "private hook marker path already exists",
                ));
            }
        }
        let arg = git_path_arg(&path)?;
        Ok((path, arg))
    }
}

fn git_path_arg(path: &Path) -> std::result::Result<String, CandidatePushError> {
    if !path.is_absolute() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::TransportUnavailable,
            "private scratch path must be absolute",
        ));
    }
    let raw = path.to_str().ok_or_else(|| {
        CandidatePushError::preflight(
            CandidatePushErrorKind::TransportUnavailable,
            "private scratch path is not valid UTF-8",
        )
    })?;
    normalize_git_path_str(raw)
}

fn normalize_git_path_str(raw: &str) -> std::result::Result<String, CandidatePushError> {
    if raw.is_empty() || raw.contains(['\n', '\r', '\0']) {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::TransportUnavailable,
            "private scratch path cannot be passed safely",
        ));
    }
    Ok(raw.replace('\\', "/"))
}

#[cfg(unix)]
fn write_pre_push_hook(path: &Path) -> io::Result<()> {
    use std::{
        io::Write,
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
    };
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(path)?;
    file.write_all(CREATE_ONLY_PRE_PUSH_HOOK.as_bytes())?;
    // Apply 0o700 on the open fd so a restrictive umask cannot drop +x.
    file.set_permissions(fs::Permissions::from_mode(0o700))?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_pre_push_hook(path: &Path) -> io::Result<()> {
    polyclave_os::write_private_file(path, CREATE_ONLY_PRE_PUSH_HOOK.as_bytes())
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn canonical_repo_dir(repo_path: &Path) -> std::result::Result<PathBuf, CandidatePushError> {
    if !repo_path.is_absolute() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "repository path must be absolute",
        ));
    }
    let canon = canonical_real_path(repo_path).map_err(|_| {
        CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "repository path is unavailable",
        )
    })?;
    if !canon.is_dir() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "repository path is not a directory",
        ));
    }
    Ok(canon)
}

fn resolve_trusted_git(
    repo_canon: &Path,
    override_path: Option<&Path>,
) -> std::result::Result<(PathBuf, PathBuf), CandidatePushError> {
    let is_valid = |candidate: &Path| -> Option<PathBuf> {
        let canon = canonical_real_path(candidate).ok()?;
        let meta = fs::metadata(&canon).ok()?;
        if !meta.is_file() || canon.starts_with(repo_canon) {
            return None;
        }
        Some(canon)
    };
    let exe = if let Some(path) = override_path {
        is_valid(path).ok_or_else(|| {
            CandidatePushError::preflight(
                CandidatePushErrorKind::InvalidInput,
                "configured git binary is invalid",
            )
        })?
    } else {
        #[cfg(unix)]
        let found = ["/usr/bin", "/bin", "/opt/homebrew/bin", "/usr/local/bin"]
            .into_iter()
            .find_map(|dir| is_valid(&Path::new(dir).join("git")));
        #[cfg(not(unix))]
        let found: Option<PathBuf> = None;

        match found {
            Some(path) => path,
            None => {
                let resolved = resolve_cli_binary(Path::new("git")).map_err(|_| {
                    CandidatePushError::preflight(
                        CandidatePushErrorKind::TransportUnavailable,
                        "git binary is unavailable",
                    )
                })?;
                is_valid(&resolved).ok_or_else(|| {
                    CandidatePushError::preflight(
                        CandidatePushErrorKind::InvalidInput,
                        "resolved git binary is inside repository",
                    )
                })?
            }
        }
    };
    let Some(dir) = exe.parent().map(Path::to_path_buf) else {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::TransportUnavailable,
            "git binary directory is unavailable",
        ));
    };
    Ok((exe, dir))
}

fn build_sanitized_git(
    git_exe: &Path,
    git_dir: &Path,
    cwd_repo: &Path,
    scratch: &ScratchDir,
    hooks_dir: &str,
    remote_auth: Option<(&str, &SecretToken)>,
) -> Command {
    let mut cmd = clean_git(git_exe, cwd_repo);
    cmd.env_clear();
    // polyclave_os::CommandTree on Windows rebuilds from std::env::vars_os()
    // and honors only explicit removals, so remove every inherited variable.
    for (key, _) in std::env::vars_os() {
        cmd.env_remove(key);
    }
    #[cfg(windows)]
    {
        for key in ["SYSTEMROOT", "WINDIR", "PATHEXT"] {
            if let Some(val) = std::env::var_os(key) {
                cmd.env(key, val);
            }
        }
        cmd.env("NoDefaultCurrentDirectoryInExePath", "1")
            .env("TEMP", &scratch.tmp)
            .env("TMP", &scratch.tmp)
            .env("USERPROFILE", &scratch.home);
    }
    #[cfg(not(windows))]
    {
        cmd.env("TMPDIR", &scratch.tmp);
    }
    cmd.env("HOME", &scratch.home)
        .env("XDG_CONFIG_HOME", &scratch.home)
        .env("PATH", git_dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .args(["-c", &format!("core.hooksPath={hooks_dir}")])
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.pager=cat",
            "-c",
            "core.sshCommand=false",
            "-c",
            "core.gitProxy=",
            "-c",
            "core.askPass=",
            "-c",
            "core.commitGraph=false",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            "push.followTags=false",
            "-c",
            "push.recurseSubmodules=no",
            "-c",
            "push.autoSetupRemote=false",
            "-c",
            "push.gpgSign=false",
            "-c",
            "http.followRedirects=false",
            "-c",
            "http.sslVerify=true",
            "-c",
            "credential.helper=",
            "-c",
            "protocol.allow=never",
        ]);
    match remote_auth {
        Some((protocol, token)) => {
            cmd.env("GIT_ALLOW_PROTOCOL", protocol)
                .env(PUBLISH_TOKEN_ENV, token.expose())
                .args([
                    "-c",
                    &format!("protocol.{protocol}.allow=always"),
                    "-c",
                    PUBLISH_CREDENTIAL_HELPER,
                ]);
        }
        None => {
            cmd.env("GIT_ALLOW_PROTOCOL", "");
        }
    }
    cmd
}

fn file_exceeds_limit(path: &Path, max_bytes: u64) -> bool {
    fs::metadata(path)
        .map(|meta| meta.len() > max_bytes)
        .unwrap_or(false)
}

struct BoundedOutput {
    status: ExitStatus,
    stdout: Vec<u8>,
}

fn run_git_bounded(
    cmd: Command,
    scratch: &ScratchDir,
    timeout: Duration,
    max_output_bytes: u64,
) -> std::result::Result<BoundedOutput, CandidatePushError> {
    let cmd_dir = scratch.next_cmd_dir()?;
    let stdout_path = cmd_dir.join("command.stdout");
    let stderr_path = cmd_dir.join("command.stderr");
    let deadline = Instant::now() + timeout;
    let res = cancellable_output(cmd, &cmd_dir, || {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "git command timed out",
            ));
        }
        if file_exceeds_limit(&stdout_path, max_output_bytes)
            || file_exceeds_limit(&stderr_path, max_output_bytes)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "git command output exceeded limit",
            ));
        }
        Ok(())
    });
    let _ = fs::remove_dir_all(&cmd_dir);
    let output = res.map_err(|err| match err.kind() {
        io::ErrorKind::TimedOut => {
            CandidatePushError::preflight(CandidatePushErrorKind::TimedOut, "git command timed out")
        }
        io::ErrorKind::InvalidData => CandidatePushError::preflight(
            CandidatePushErrorKind::OutputLimitExceeded,
            "git command output exceeded configured limit",
        ),
        _ => CandidatePushError::preflight(
            CandidatePushErrorKind::TransportUnavailable,
            "git command could not complete",
        ),
    })?;
    if output.stdout.len() as u64 > max_output_bytes
        || output.stderr.len() as u64 > max_output_bytes
    {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::OutputLimitExceeded,
            "git command output exceeded configured limit",
        ));
    }
    Ok(BoundedOutput {
        status: output.status,
        stdout: output.stdout,
    })
}

fn prepare_isolated_bare_repo(
    git_exe: &Path,
    git_dir: &Path,
    repo_canon: &Path,
    scratch: &ScratchDir,
    pusher: &CandidateGitPusher,
) -> std::result::Result<PathBuf, CandidatePushError> {
    let mut cmd = build_sanitized_git(
        git_exe,
        git_dir,
        repo_canon,
        scratch,
        &scratch.empty_hooks_arg,
        None,
    );
    cmd.args(["rev-parse", "--git-common-dir"]);
    let out = run_git_bounded(cmd, scratch, pusher.timeout, pusher.max_output_bytes)?;
    if !out.status.success() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "source path is not a valid Git repository",
        ));
    }
    let raw = std::str::from_utf8(&out.stdout)
        .map_err(|_| {
            CandidatePushError::preflight(
                CandidatePushErrorKind::InvalidInput,
                "repository metadata path is not valid UTF-8",
            )
        })?
        .trim();
    if raw.is_empty() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "repository metadata directory could not be resolved",
        ));
    }
    let common_dir = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        repo_canon.join(raw)
    };
    let objects_dir = canonical_real_path(&common_dir.join("objects")).map_err(|_| {
        CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "repository object store is unavailable",
        )
    })?;
    if !objects_dir.is_dir() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "repository object store is unavailable",
        ));
    }
    let objects_str = objects_dir
        .to_str()
        .ok_or_else(|| {
            CandidatePushError::preflight(
                CandidatePushErrorKind::InvalidInput,
                "repository object store path is not valid UTF-8",
            )
        })?
        .replace('\\', "/");
    if objects_str.contains(['\n', '\r', '\0'])
        || objects_str.starts_with('"')
        || objects_str.starts_with('#')
    {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "repository object store path cannot be referenced safely",
        ));
    }

    let bare = scratch.bare.clone();
    for rel in ["refs/heads", "refs/tags", "objects/info"] {
        fs::create_dir_all(bare.join(rel)).map_err(|_| {
            CandidatePushError::preflight(
                CandidatePushErrorKind::TransportUnavailable,
                "could not prepare isolated Git directory",
            )
        })?;
    }
    fs::write(bare.join("HEAD"), "ref: refs/heads/main\n")
        .and_then(|()| {
            fs::write(
                bare.join("config"),
                "[core]\n\trepositoryformatversion = 0\n\tbare = true\n\tfsmonitor = false\n",
            )
        })
        .and_then(|()| {
            fs::write(
                bare.join("objects/info/alternates"),
                format!("{objects_str}\n"),
            )
        })
        .map_err(|_| {
            CandidatePushError::preflight(
                CandidatePushErrorKind::TransportUnavailable,
                "could not prepare isolated Git directory",
            )
        })?;
    Ok(bare)
}

fn check_ref_format(
    git_exe: &Path,
    git_dir: &Path,
    bare: &Path,
    scratch: &ScratchDir,
    full_ref: &str,
    pusher: &CandidateGitPusher,
) -> std::result::Result<(), CandidatePushError> {
    let mut cmd = build_sanitized_git(
        git_exe,
        git_dir,
        bare,
        scratch,
        &scratch.empty_hooks_arg,
        None,
    );
    cmd.args(["check-ref-format", full_ref]);
    let out = run_git_bounded(cmd, scratch, pusher.timeout, pusher.max_output_bytes)?;
    if !out.status.success() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::InvalidInput,
            "candidate ref failed Git format validation",
        ));
    }
    Ok(())
}

fn verify_local_commit_and_ancestry(
    git_exe: &Path,
    git_dir: &Path,
    bare: &Path,
    scratch: &ScratchDir,
    base_sha: &str,
    head_sha: &str,
    pusher: &CandidateGitPusher,
) -> std::result::Result<(), CandidatePushError> {
    for (oid, label) in [
        (base_sha, "expected baseline commit does not exist locally"),
        (head_sha, "expected candidate commit does not exist locally"),
    ] {
        let mut cmd = build_sanitized_git(
            git_exe,
            git_dir,
            bare,
            scratch,
            &scratch.empty_hooks_arg,
            None,
        );
        cmd.args(["cat-file", "-t", oid]);
        let out = run_git_bounded(cmd, scratch, pusher.timeout, pusher.max_output_bytes)?;
        if !out.status.success() || out.stdout.trim_ascii() != b"commit" {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::LocalCommitMissing,
                label,
            ));
        }
    }
    let mut cmd = build_sanitized_git(
        git_exe,
        git_dir,
        bare,
        scratch,
        &scratch.empty_hooks_arg,
        None,
    );
    cmd.args(["merge-base", "--is-ancestor", base_sha, head_sha]);
    let out = run_git_bounded(cmd, scratch, pusher.timeout, pusher.max_output_bytes)?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(1) => Err(CandidatePushError::preflight(
            CandidatePushErrorKind::LocalAncestryInvalid,
            "expected candidate commit is not a descendant of baseline",
        )),
        _ => Err(CandidatePushError::preflight(
            CandidatePushErrorKind::TransportUnavailable,
            "could not verify local commit ancestry",
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn read_remote_tips_in_bare(
    git_exe: &Path,
    git_dir: &Path,
    bare: &Path,
    scratch: &ScratchDir,
    protocol: &str,
    token: &SecretToken,
    url: &str,
    dest_ref: &str,
    timeout: Duration,
    max_output_bytes: u64,
) -> std::result::Result<CandidateRemoteTips, CandidatePushError> {
    let mut cmd = build_sanitized_git(
        git_exe,
        git_dir,
        bare,
        scratch,
        &scratch.empty_hooks_arg,
        Some((protocol, token)),
    );
    cmd.args(["ls-remote", "--refs", "--", url, REMOTE_MAIN_REF, dest_ref]);
    let out = run_git_bounded(cmd, scratch, timeout, max_output_bytes)?;
    if !out.status.success() {
        return Err(CandidatePushError::preflight(
            CandidatePushErrorKind::TransportUnavailable,
            "could not read remote refs",
        ));
    }
    parse_ls_remote_tips(&out.stdout, dest_ref)
}

fn parse_ls_remote_tips(
    stdout: &[u8],
    dest_ref: &str,
) -> std::result::Result<CandidateRemoteTips, CandidatePushError> {
    let text = std::str::from_utf8(stdout).map_err(|_| {
        CandidatePushError::preflight(
            CandidatePushErrorKind::ProtocolError,
            "remote ref listing was not valid UTF-8",
        )
    })?;
    let mut main_sha = None;
    let mut candidate_sha = None;
    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let Some((oid, name)) = line.split_once('\t') else {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::ProtocolError,
                "remote ref listing had an invalid format",
            ));
        };
        if name.contains('\t') || !is_full_oid(oid) {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::ProtocolError,
                "remote ref listing contained an invalid object ID",
            ));
        }
        if name == REMOTE_MAIN_REF {
            if main_sha.replace(oid.to_owned()).is_some() {
                return Err(CandidatePushError::preflight(
                    CandidatePushErrorKind::ProtocolError,
                    "remote ref listing duplicated main ref",
                ));
            }
        } else if name == dest_ref {
            if candidate_sha.replace(oid.to_owned()).is_some() {
                return Err(CandidatePushError::preflight(
                    CandidatePushErrorKind::ProtocolError,
                    "remote ref listing duplicated candidate ref",
                ));
            }
        } else {
            return Err(CandidatePushError::preflight(
                CandidatePushErrorKind::ProtocolError,
                "remote ref listing contained an unexpected ref",
            ));
        }
    }
    Ok(CandidateRemoteTips {
        main_sha,
        candidate_sha,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HookConfirmation {
    Allowed,
    NotAllowed,
}

enum PushAttempt {
    Exited {
        success: bool,
        porcelain: PorcelainOutcome,
        hook: HookConfirmation,
    },
    Failed,
}

fn read_hook_confirmation(marker_path: &Path) -> HookConfirmation {
    let is_regular_file = fs::symlink_metadata(marker_path)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false);
    if !is_regular_file {
        return HookConfirmation::NotAllowed;
    }
    match fs::read(marker_path) {
        Ok(bytes) if bytes.trim_ascii() == b"allow" => HookConfirmation::Allowed,
        _ => HookConfirmation::NotAllowed,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_native_push(
    git_exe: &Path,
    git_dir: &Path,
    bare: &Path,
    scratch: &ScratchDir,
    protocol: &str,
    token: &SecretToken,
    url: &str,
    expected_sha: &str,
    dest_ref: &str,
    marker_path: &Path,
    marker_arg: &str,
    timeout: Duration,
    max_output_bytes: u64,
) -> PushAttempt {
    let mut cmd = build_sanitized_git(
        git_exe,
        git_dir,
        bare,
        scratch,
        &scratch.push_hooks_arg,
        Some((protocol, token)),
    );
    cmd.env(PRE_PUSH_EXPECTED_REF_ENV, dest_ref)
        .env(PRE_PUSH_EXPECTED_OID_ENV, expected_sha)
        .env(PRE_PUSH_MARKER_ENV, marker_arg);
    let refspec = format!("{expected_sha}:{dest_ref}");
    cmd.args([
        "push",
        "--porcelain",
        "--no-follow-tags",
        "--recurse-submodules=no",
        "--",
        url,
        &refspec,
    ]);
    let res = run_git_bounded(cmd, scratch, timeout, max_output_bytes);
    let hook = read_hook_confirmation(marker_path);
    let _ = fs::remove_file(marker_path);
    match res {
        Ok(out) => PushAttempt::Exited {
            success: out.status.success(),
            porcelain: parse_push_porcelain(&out.stdout, expected_sha, dest_ref),
            hook,
        },
        Err(_) => PushAttempt::Failed,
    }
}

fn classify_post_push(
    req: &CandidatePushRequest,
    dest_ref: &str,
    push_attempt: PushAttempt,
    observed: CandidateRemoteTips,
) -> std::result::Result<CandidatePushOutcome, CandidatePushError> {
    if matches!(
        push_attempt,
        PushAttempt::Exited {
            porcelain: PorcelainOutcome::ForbiddenOrUnexpected,
            ..
        }
    ) {
        return Err(CandidatePushError::after_push(
            CandidatePushErrorKind::ProtocolError,
            "push output reported an unexpected ref update",
            Some(observed),
        ));
    }

    if matches!(
        push_attempt,
        PushAttempt::Exited {
            porcelain: PorcelainOutcome::FastForward,
            ..
        }
    ) {
        return Err(CandidatePushError::after_push(
            CandidatePushErrorKind::ProtocolError,
            "push reported a fast-forward update instead of create-only",
            Some(observed),
        ));
    }

    if matches!(
        push_attempt,
        PushAttempt::Exited {
            porcelain: PorcelainOutcome::NewBranch,
            hook: HookConfirmation::NotAllowed,
            ..
        }
    ) {
        return Err(CandidatePushError::after_push(
            CandidatePushErrorKind::ProtocolError,
            "create-only pre-push hook did not confirm execution",
            Some(observed),
        ));
    }

    if observed.main_sha.as_deref() == Some(req.expected_base_sha.as_str())
        && observed.candidate_sha.as_deref() == Some(req.expected_sha.as_str())
    {
        let status = match push_attempt {
            PushAttempt::Exited {
                success: true,
                porcelain: PorcelainOutcome::NewBranch,
                hook: HookConfirmation::Allowed,
            } => CandidatePushStatus::Pushed,
            _ => CandidatePushStatus::Reconciled,
        };
        return Ok(CandidatePushOutcome {
            status,
            repo_slug: req.target.repo_slug().to_owned(),
            lead_branch: req.lead_branch.clone(),
            candidate_ref: dest_ref.to_owned(),
            remote_main_sha: req.expected_base_sha.clone(),
            remote_candidate_sha: req.expected_sha.clone(),
            push_attempted: true,
        });
    }

    if observed
        .candidate_sha
        .as_deref()
        .is_some_and(|sha| sha != req.expected_sha)
    {
        return Err(CandidatePushError::after_push(
            CandidatePushErrorKind::CandidateConflict,
            "remote candidate branch points to a different commit",
            Some(observed),
        ));
    }

    match observed.main_sha.as_deref() {
        None => {
            return Err(CandidatePushError::after_push(
                CandidatePushErrorKind::BaselineMissing,
                "remote main branch is missing after push",
                Some(observed),
            ));
        }
        Some(main_sha) if main_sha != req.expected_base_sha => {
            return Err(CandidatePushError::after_push(
                CandidatePushErrorKind::BaselineMismatch,
                "remote main branch changed during push",
                Some(observed),
            ));
        }
        Some(_) => {}
    }

    match push_attempt {
        PushAttempt::Exited {
            success: false,
            porcelain: PorcelainOutcome::Rejected,
            ..
        } => Err(CandidatePushError::after_push(
            CandidatePushErrorKind::PushRejected,
            "remote rejected candidate push",
            Some(observed),
        )),
        PushAttempt::Exited { success: true, .. } => Err(CandidatePushError::after_push(
            CandidatePushErrorKind::PostPushMismatch,
            "remote read-back did not confirm pushed candidate",
            Some(observed),
        )),
        PushAttempt::Exited { success: false, .. } | PushAttempt::Failed => {
            Err(CandidatePushError::after_push(
                CandidatePushErrorKind::AmbiguousTransport,
                "push failed or timed out without confirmed remote state",
                Some(observed),
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PorcelainOutcome {
    NewBranch,
    UpToDate,
    FastForward,
    Rejected,
    ForbiddenOrUnexpected,
    Unrecognized,
}

fn parse_push_porcelain(
    stdout: &[u8],
    expected_src_sha: &str,
    expected_dest_ref: &str,
) -> PorcelainOutcome {
    let Ok(text) = std::str::from_utf8(stdout) else {
        return PorcelainOutcome::Unrecognized;
    };
    let mut lines = text.lines().map(|l| l.strip_suffix('\r').unwrap_or(l));
    let Some(header) = lines.next() else {
        return PorcelainOutcome::Unrecognized;
    };
    if !header.starts_with("To ") {
        return PorcelainOutcome::Unrecognized;
    }
    let mut seen = None;
    let mut saw_done = false;
    for line in lines {
        if saw_done {
            return PorcelainOutcome::ForbiddenOrUnexpected;
        }
        if line == "Done" {
            saw_done = true;
            continue;
        }
        let mut parts = line.split('\t');
        let (Some(flag), Some(ref_pair), Some(_summary), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return PorcelainOutcome::Unrecognized;
        };
        let Some((src, dst)) = ref_pair.split_once(':') else {
            return PorcelainOutcome::ForbiddenOrUnexpected;
        };
        if seen.is_some() || src != expected_src_sha || dst != expected_dest_ref {
            return PorcelainOutcome::ForbiddenOrUnexpected;
        }
        let outcome = match flag {
            "*" => PorcelainOutcome::NewBranch,
            "=" => PorcelainOutcome::UpToDate,
            " " => PorcelainOutcome::FastForward,
            "!" => PorcelainOutcome::Rejected,
            _ => return PorcelainOutcome::ForbiddenOrUnexpected,
        };
        seen = Some(outcome);
    }
    match seen {
        Some(PorcelainOutcome::Rejected) => PorcelainOutcome::Rejected,
        Some(other) if saw_done => other,
        _ => PorcelainOutcome::Unrecognized,
    }
}

#[cfg(test)]
fn percent_encode_file_url_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        let unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/' | b':');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    const SENTINEL_TOKEN: &str = "ghs_test_sentinel_token_not_real_99";

    struct ScratchFixture {
        _dir: tempfile::TempDir,
        repo: PathBuf,
        github: PathBuf,
        remote: PathBuf,
        base_sha: String,
        c1_sha: String,
        c2_sha: String,
        c3_sha: String,
        unrelated_sha: String,
        tag_oid: String,
    }

    fn real_git() -> PathBuf {
        resolve_cli_binary(Path::new("git")).expect("git must be installed")
    }

    fn git_ok(dir: &Path, args: &[&str]) -> String {
        let out = clean_git(&real_git(), dir)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .args(args)
            .output()
            .expect("spawn git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .expect("utf8")
            .trim()
            .to_owned()
    }

    fn commit_file(dir: &Path, file: &str, contents: &str, msg: &str) -> String {
        fs::write(dir.join(file), contents).unwrap();
        git_ok(dir, &["add", file]);
        git_ok(
            dir,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-m",
                msg,
            ],
        );
        git_ok(dir, &["rev-parse", "HEAD"])
    }

    fn setup_fixture() -> ScratchFixture {
        let dir = tempfile::tempdir().unwrap();
        // Include a space to verify path handling in alternates and file:// URLs.
        let root = dir.path().join("space root");
        let repo = root.join("repo");
        let github = root.join("github");
        let remote = github.join("org/repo.git");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&remote).unwrap();

        git_ok(&remote, &["init", "--bare", "--template="]);
        git_ok(&repo, &["init", "-b", "main", "--template="]);
        let base_sha = commit_file(&repo, "base.txt", "base\n", "base");
        git_ok(&repo, &["checkout", "-b", "lead/job"]);
        let c1_sha = commit_file(&repo, "one.txt", "one\n", "c1");
        let c2_sha = commit_file(&repo, "two.txt", "two\n", "c2");
        let c3_sha = commit_file(&repo, "three.txt", "three\n", "c3");

        git_ok(
            &repo,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "tag",
                "-a",
                "v1-cand",
                "-m",
                "candidate tag",
                &c2_sha,
            ],
        );
        let tag_oid = git_ok(&repo, &["rev-parse", "refs/tags/v1-cand"]);
        git_ok(&repo, &["branch", "lead/other", &c1_sha]);

        git_ok(&repo, &["checkout", "--orphan", "unrelated"]);
        git_ok(&repo, &["rm", "-rf", "."]);
        let unrelated_sha = commit_file(&repo, "other.txt", "other\n", "unrelated root");
        git_ok(&repo, &["checkout", "main"]);

        // Seed remote main only.
        git_ok(
            &repo,
            &[
                "push",
                remote.to_str().unwrap(),
                &format!("{base_sha}:refs/heads/main"),
            ],
        );

        ScratchFixture {
            _dir: dir,
            repo,
            github,
            remote,
            base_sha,
            c1_sha,
            c2_sha,
            c3_sha,
            unrelated_sha,
            tag_oid,
        }
    }

    fn remote_refs(remote: &Path) -> Vec<(String, String)> {
        let out = git_ok(
            remote,
            &["for-each-ref", "--format=%(objectname) %(refname)"],
        );
        if out.is_empty() {
            return Vec::new();
        }
        out.lines()
            .map(|line| {
                let (oid, name) = line.split_once(' ').unwrap();
                (name.to_owned(), oid.to_owned())
            })
            .collect()
    }

    fn req(
        fix: &ScratchFixture,
        branch: &str,
        expected_sha: &str,
        base_sha: &str,
    ) -> CandidatePushRequest {
        CandidatePushRequest {
            target: PublishTarget::for_tests("org/repo"),
            repo_path: fix.repo.clone(),
            lead_branch: branch.to_owned(),
            expected_sha: expected_sha.to_owned(),
            expected_base_sha: base_sha.to_owned(),
        }
    }

    #[cfg(unix)]
    fn write_exec(path: &Path, body: &str) {
        fs::write(path, body).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    fn make_logging_git_wrapper(dir: &Path, argv_log: &Path, stderr_log: &Path) -> PathBuf {
        let wrapper = dir.join("git-log-wrapper");
        write_exec(
            &wrapper,
            &format!(
                "#!/bin/sh\nprintf 'ARGV:' >> '{argv}'\nfor a in \"$@\"; do printf ' [%s]' \"$a\" >> '{argv}'; done\nprintf '\\nTOKEN:%s\\n' \"${{{env}:+set}}\" >> '{argv}'\n'{git}' \"$@\" 2>> '{stderr}'\n",
                argv = argv_log.display(),
                env = PUBLISH_TOKEN_ENV,
                git = real_git().display(),
                stderr = stderr_log.display(),
            ),
        );
        wrapper
    }

    #[cfg(unix)]
    fn count_subcommand(argv_log: &Path, subcommand: &str) -> usize {
        let Ok(text) = fs::read_to_string(argv_log) else {
            return 0;
        };
        let needle = format!("[{subcommand}]");
        text.lines()
            .filter(|line| line.starts_with("ARGV:") && line.contains(&needle))
            .count()
    }

    #[test]
    fn production_default_targets_github_https_and_redacts_debug() {
        let pusher = CandidateGitPusher::default();
        let target = PublishTarget::for_tests("org/repo");
        assert_eq!(pusher.allowed_protocol(), "https");
        assert_eq!(
            pusher.remote_url(&target).unwrap(),
            "https://github.com/org/repo.git"
        );
        let debug = format!("{pusher:?}");
        assert!(debug.contains("https"), "{debug}");
        assert!(!debug.contains("token"), "{debug}");
        assert!(!debug.contains("secret"), "{debug}");
    }

    #[test]
    fn parse_push_porcelain_rejects_forced_deleted_and_extra_ref_lines() {
        let sha = "a".repeat(40);
        let dest = "refs/heads/lead/job";
        assert_eq!(
            parse_push_porcelain(
                format!(
                    "To https://github.com/org/repo.git\n*\t{sha}:{dest}\t[new branch]\nDone\n"
                )
                .as_bytes(),
                &sha,
                dest
            ),
            PorcelainOutcome::NewBranch
        );
        assert_eq!(
            parse_push_porcelain(
                format!(
                    "To https://github.com/org/repo.git\n=\t{sha}:{dest}\t[up to date]\nDone\n"
                )
                .as_bytes(),
                &sha,
                dest
            ),
            PorcelainOutcome::UpToDate
        );
        assert_eq!(
            parse_push_porcelain(
                format!("To https://github.com/org/repo.git\n \t{sha}:{dest}\t0000..1111\nDone\n")
                    .as_bytes(),
                &sha,
                dest
            ),
            PorcelainOutcome::FastForward
        );
        assert_eq!(
            parse_push_porcelain(
                format!(
                    "To https://github.com/org/repo.git\n!\t{sha}:{dest}\t[rejected] (non-fast-forward)\n"
                )
                .as_bytes(),
                &sha,
                dest
            ),
            PorcelainOutcome::Rejected
        );
        for bad in [
            format!("To u\n+\t{sha}:{dest}\tforced\nDone\n"),
            format!("To u\n-\t{sha}:{dest}\t[deleted]\nDone\n"),
            format!("To u\n*\t{sha}:refs/heads/main\t[new branch]\nDone\n"),
            format!("To u\n*\t{}b:{dest}\t[new branch]\nDone\n", "a".repeat(39)),
            format!(
                "To u\n*\t{sha}:{dest}\t[new branch]\n*\t{sha}:refs/heads/other\t[new branch]\nDone\n"
            ),
        ] {
            assert_eq!(
                parse_push_porcelain(bad.as_bytes(), &sha, dest),
                PorcelainOutcome::ForbiddenOrUnexpected,
                "{bad}"
            );
        }
        assert_eq!(
            parse_push_porcelain(
                format!("To u\n*\t{sha}:{dest}\t[new branch]\n").as_bytes(),
                &sha,
                dest
            ),
            PorcelainOutcome::Unrecognized
        );
    }

    #[test]
    fn validates_lead_branch_names_oids_and_targets() {
        for good in ["lead/d35", "lead/job-1_a.b", "lead/nested/job", "lead/main"] {
            assert!(validate_lead_branch(good).is_ok(), "{good}");
        }
        let long_branch = format!("lead/{}", "a".repeat(MAX_LEAD_BRANCH_BYTES));
        for bad in [
            "",
            " ",
            " lead/x",
            "lead/x ",
            "lead/x\n",
            "main",
            "HEAD",
            "feat/x",
            "refs/heads/lead/x",
            "refs/remotes/origin/lead/x",
            "lead/",
            "lead//x",
            "lead/x/",
            "lead/.",
            "lead/..",
            "lead/.hidden",
            "lead/x.lock",
            "lead/a.lock/b",
            "lead/x.",
            "lead/a..b",
            "lead/a@{b}",
            "lead/a:b",
            "lead/a~1",
            "lead/a^1",
            "lead/a?b",
            "lead/a*b",
            "lead/a[b",
            "lead/a\\b",
            "lead/a b",
            "lead/a\tb",
            "lead/a\x00b",
            "lead/a\u{007f}",
            long_branch.as_str(),
        ] {
            assert!(validate_lead_branch(bad).is_err(), "{bad:?}");
        }
        for bad_slug in [
            "org/repo.git",
            "org/repo/",
            "org/repo?x=1",
            "../repo",
            "org/evil/extra",
        ] {
            let target = PublishTarget::for_tests(bad_slug);
            assert!(validate_publish_target(&target).is_err(), "{bad_slug}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn invalid_inputs_and_bad_tokens_never_invoke_git() {
        let fix = setup_fixture();
        let argv_log = fix._dir.path().join("argv.log");
        let stderr_log = fix._dir.path().join("stderr.log");
        let wrapper = make_logging_git_wrapper(fix._dir.path(), &argv_log, &stderr_log);
        let pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper.clone())
            .with_token(SENTINEL_TOKEN);

        for bad_branch in [
            "main",
            "feat/x",
            "refs/heads/lead/job",
            "lead/a..b",
            "lead/x.lock",
        ] {
            let err = pusher
                .push_candidate(req(&fix, bad_branch, &fix.c2_sha, &fix.base_sha))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::InvalidInput);
            assert!(!err.push_attempted);
        }
        for (sha, base) in [
            (fix.c2_sha[..12].to_owned(), fix.base_sha.clone()),
            (fix.c2_sha.to_ascii_uppercase(), fix.base_sha.clone()),
            (fix.base_sha.clone(), fix.base_sha.clone()),
            (fix.c2_sha.clone(), fix.base_sha[..12].to_owned()),
        ] {
            let err = pusher
                .push_candidate(req(&fix, "lead/job", &sha, &base))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::InvalidInput);
            assert!(!err.push_attempted);
        }
        let mut bad_target_req = req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha);
        bad_target_req.target = PublishTarget::for_tests("org/repo?injected=1");
        assert_eq!(
            pusher
                .push_candidate(bad_target_req)
                .await
                .unwrap_err()
                .kind,
            CandidatePushErrorKind::InvalidInput
        );
        assert!(!argv_log.exists(), "invalid inputs must not invoke git");

        for bad_tok in ["", "tok\nurl=https://evil.invalid", "tok\rbad", "tok\0bad"] {
            let bad_pusher = CandidateGitPusher::with_local_base(&fix.github)
                .with_git_binary(wrapper.clone())
                .with_token(bad_tok);
            let err = bad_pusher
                .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::CredentialUnavailable);
            assert!(!err.push_attempted);
            assert!(!format!("{err} {err:?}").contains("tok"));
        }
        assert!(!argv_log.exists(), "bad credentials must not invoke git");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn publishes_exact_pinned_candidate_without_force_tags_hooks_or_url_rewrite() {
        let fix = setup_fixture();
        // Poison local repo config with URL rewrites, hooks, fsmonitor, credential helper, tags, submodules.
        let marker_hook = fix._dir.path().join("hook-ran");
        let marker_fsm = fix._dir.path().join("fsm-ran");
        let marker_cred = fix._dir.path().join("cred-ran");
        let hook_dir = fix._dir.path().join("evil-hooks");
        fs::create_dir_all(&hook_dir).unwrap();
        write_exec(
            &hook_dir.join("pre-push"),
            &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker_hook.display()),
        );
        let fsm = fix._dir.path().join("evil-fsm");
        write_exec(
            &fsm,
            &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker_fsm.display()),
        );
        let cred = fix._dir.path().join("evil-cred");
        write_exec(
            &cred,
            &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker_cred.display()),
        );
        git_ok(
            &fix.repo,
            &[
                "config",
                "url.file:///nonexistent-evil/.insteadOf",
                "file://",
            ],
        );
        git_ok(
            &fix.repo,
            &[
                "config",
                "url.file:///nonexistent-evil/.pushInsteadOf",
                "file://",
            ],
        );
        git_ok(
            &fix.repo,
            &["config", "core.hooksPath", hook_dir.to_str().unwrap()],
        );
        git_ok(
            &fix.repo,
            &["config", "core.fsmonitor", fsm.to_str().unwrap()],
        );
        git_ok(
            &fix.repo,
            &["config", "credential.helper", cred.to_str().unwrap()],
        );
        git_ok(&fix.repo, &["config", "push.followTags", "true"]);
        git_ok(
            &fix.repo,
            &["config", "push.recurseSubmodules", "on-demand"],
        );

        // Local lead/job points to c3 while request pins c2.
        assert_eq!(
            git_ok(&fix.repo, &["rev-parse", "refs/heads/lead/job"]),
            fix.c3_sha
        );

        let argv_log = fix._dir.path().join("argv.log");
        let stderr_log = fix._dir.path().join("stderr.log");
        let wrapper = make_logging_git_wrapper(fix._dir.path(), &argv_log, &stderr_log);
        let pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper)
            .with_token(SENTINEL_TOKEN);

        let outcome = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap();
        assert_eq!(outcome.status, CandidatePushStatus::Pushed);
        assert!(outcome.push_attempted);
        assert_eq!(outcome.remote_main_sha, fix.base_sha);
        assert_eq!(outcome.remote_candidate_sha, fix.c2_sha);
        assert_eq!(outcome.candidate_ref, "refs/heads/lead/job");

        // Remote holds only main (unchanged) and exact pinned c2 (not c3, no tags, no lead/other).
        assert_eq!(
            remote_refs(&fix.remote),
            vec![
                ("refs/heads/lead/job".to_owned(), fix.c2_sha.clone()),
                ("refs/heads/main".to_owned(), fix.base_sha.clone()),
            ]
        );
        assert!(!marker_hook.exists());
        assert!(!marker_fsm.exists());
        assert!(!marker_cred.exists());

        let argv = fs::read_to_string(&argv_log).unwrap();
        assert!(!argv.contains(SENTINEL_TOKEN), "{argv}");
        let mut saw_push = false;
        let mut lines = argv.lines();
        while let (Some(call), Some(tok)) = (lines.next(), lines.next()) {
            let talks_to_remote = call.contains("[ls-remote]") || call.contains("[push]");
            assert_eq!(tok == "TOKEN:set", talks_to_remote, "{call} {tok}");
            if call.contains("[push]") {
                saw_push = true;
                for forbidden in [
                    "[--force]",
                    "[-f]",
                    "[--force-with-lease",
                    "[--no-verify]",
                    "[--tags]",
                    "[--follow-tags]",
                    "[origin]",
                    &format!("[+{}:", fix.c2_sha),
                ] {
                    assert!(!call.contains(forbidden), "forbidden {forbidden} in {call}");
                }
                for required in [
                    "[--porcelain]",
                    "[--no-follow-tags]",
                    "[--recurse-submodules=no]",
                    "[--]",
                    &format!("[{}:refs/heads/lead/job]", fix.c2_sha),
                ] {
                    assert!(call.contains(required), "missing {required} in {call}");
                }
                let hooks_prefix = "[core.hooksPath=";
                let hooks_start = call
                    .find(hooks_prefix)
                    .unwrap_or_else(|| panic!("missing core.hooksPath in {call}"))
                    + hooks_prefix.len();
                let hooks_rest = &call[hooks_start..];
                let hooks_end = hooks_rest
                    .find(']')
                    .unwrap_or_else(|| panic!("unterminated core.hooksPath in {call}"));
                let hooks_path = Path::new(&hooks_rest[..hooks_end]);
                assert!(hooks_path.is_absolute(), "non-absolute hooksPath: {call}");
                assert!(
                    !hooks_path.starts_with(&fix.repo),
                    "hooksPath must not point inside source repo: {call}"
                );
                assert!(
                    !hooks_path.starts_with(&hook_dir),
                    "hooksPath must not point at project hooks: {call}"
                );
            }
        }
        assert!(saw_push, "{argv}");
        let stderr = fs::read_to_string(&stderr_log).unwrap_or_default();
        assert!(!stderr.contains(SENTINEL_TOKEN), "{stderr}");

        // Repeat call reconciles identical tips without invoking git push again.
        let before_pushes = count_subcommand(&argv_log, "push");
        let repeat = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap();
        assert_eq!(repeat.status, CandidatePushStatus::AlreadyPublished);
        assert!(!repeat.push_attempted);
        assert_eq!(repeat.remote_main_sha, fix.base_sha);
        assert_eq!(repeat.remote_candidate_sha, fix.c2_sha);
        assert_eq!(count_subcommand(&argv_log, "push"), before_pushes);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_stale_or_missing_baseline_and_bad_ancestry() {
        let fix = setup_fixture();
        let argv_log = fix._dir.path().join("argv.log");
        let stderr_log = fix._dir.path().join("stderr.log");
        let wrapper = make_logging_git_wrapper(fix._dir.path(), &argv_log, &stderr_log);
        let pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper)
            .with_token(SENTINEL_TOKEN);

        // Non-descendant base and unknown/tag OIDs fail locally before any remote call.
        let err = pusher
            .push_candidate(req(&fix, "lead/job", &fix.unrelated_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::LocalAncestryInvalid);
        assert!(!err.push_attempted);

        let err = pusher
            .push_candidate(req(&fix, "lead/job", &fix.tag_oid, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::LocalCommitMissing);
        assert!(!err.push_attempted);

        let err = pusher
            .push_candidate(req(&fix, "lead/job", &"f".repeat(40), &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::LocalCommitMissing);
        assert!(!err.push_attempted);

        // Remote main advanced (even as a fast-forward): stale baseline must be refused.
        git_ok(
            &fix.repo,
            &[
                "push",
                fix.remote.to_str().unwrap(),
                &format!("{}:refs/heads/main", fix.c1_sha),
            ],
        );
        let err = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::BaselineMismatch);
        assert!(!err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix.c1_sha.clone()),
                candidate_sha: None,
            })
        );
        assert_eq!(count_subcommand(&argv_log, "push"), 0);

        // Remote main missing.
        git_ok(&fix.remote, &["update-ref", "-d", "refs/heads/main"]);
        let err = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::BaselineMissing);
        assert!(!err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: None,
                candidate_sha: None,
            })
        );
        assert_eq!(count_subcommand(&argv_log, "push"), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_foreign_or_existing_different_candidate_even_if_fast_forwardable() {
        let fix = setup_fixture();
        let argv_log = fix._dir.path().join("argv.log");
        let stderr_log = fix._dir.path().join("stderr.log");
        let wrapper = make_logging_git_wrapper(fix._dir.path(), &argv_log, &stderr_log);
        let pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper)
            .with_token(SENTINEL_TOKEN);

        for existing in [&fix.unrelated_sha, &fix.c1_sha, &fix.c3_sha] {
            // Seed the disposable remote fixture (fixture setup only).
            git_ok(
                &fix.repo,
                &[
                    "push",
                    "--force",
                    fix.remote.to_str().unwrap(),
                    &format!("{existing}:refs/heads/lead/job"),
                ],
            );
            let err = pusher
                .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::CandidateConflict);
            assert!(!err.push_attempted);
            assert_eq!(
                err.observed_tips,
                Some(CandidateRemoteTips {
                    main_sha: Some(fix.base_sha.clone()),
                    candidate_sha: Some(existing.clone()),
                })
            );
            assert_eq!(
                git_ok(&fix.remote, &["rev-parse", "refs/heads/lead/job"]),
                *existing
            );
        }
        assert_eq!(count_subcommand(&argv_log, "push"), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reconciles_lost_ack_and_distinguishes_ambiguous_outcomes() {
        // Case A: push lands on remote, then wrapper exits 1 (lost ack); read-back reconciles.
        let fix = setup_fixture();
        let wrapper_lost_ack = fix._dir.path().join("git-lost-ack");
        let argv_log = fix._dir.path().join("argv-lost.log");
        write_exec(
            &wrapper_lost_ack,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '[%s] ' \"$a\" >> '{argv}'; done\nprintf '\\n' >> '{argv}'\n'{git}' \"$@\"\nrc=$?\nfor a in \"$@\"; do if [ \"$a\" = push ]; then exit 1; fi; done\nexit $rc\n",
                argv = argv_log.display(),
                git = real_git().display(),
            ),
        );
        let pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper_lost_ack)
            .with_token(SENTINEL_TOKEN);
        let outcome = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap();
        assert_eq!(outcome.status, CandidatePushStatus::Reconciled);
        assert!(outcome.push_attempted);
        assert_eq!(outcome.remote_candidate_sha, fix.c2_sha);
        assert_eq!(outcome.remote_main_sha, fix.base_sha);

        // Repeat after reconciliation skips push.
        let pushes = count_subcommand(&argv_log, "push");
        let repeat = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap();
        assert_eq!(repeat.status, CandidatePushStatus::AlreadyPublished);
        assert!(!repeat.push_attempted);
        assert_eq!(count_subcommand(&argv_log, "push"), pushes);

        // Case B: push lands, then push AND read-back both fail -> AmbiguousTransport.
        let fix_b = setup_fixture();
        let flag = fix_b._dir.path().join("pushed-once");
        let wrapper_disconnect = fix_b._dir.path().join("git-disconnect");
        write_exec(
            &wrapper_disconnect,
            &format!(
                "#!/bin/sh\nis_push=0\nis_ls=0\nfor a in \"$@\"; do\n  [ \"$a\" = push ] && is_push=1\n  [ \"$a\" = ls-remote ] && is_ls=1\ndone\nif [ \"$is_ls\" = 1 ] && [ -f '{flag}' ]; then exit 128; fi\n'{git}' \"$@\"\nrc=$?\nif [ \"$is_push\" = 1 ]; then : > '{flag}'; exit 128; fi\nexit $rc\n",
                flag = flag.display(),
                git = real_git().display(),
            ),
        );
        let pusher_b = CandidateGitPusher::with_local_base(&fix_b.github)
            .with_git_binary(wrapper_disconnect)
            .with_token(SENTINEL_TOKEN);
        let err = pusher_b
            .push_candidate(req(&fix_b, "lead/job", &fix_b.c2_sha, &fix_b.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::AmbiguousTransport);
        assert!(err.push_attempted);
        assert!(err.observed_tips.is_none());
        assert_eq!(
            git_ok(&fix_b.remote, &["rev-parse", "refs/heads/lead/job"]),
            fix_b.c2_sha
        );

        // Case C: push fails without landing and without porcelain '!' -> AmbiguousTransport with observed_tips.
        let fix_c = setup_fixture();
        let wrapper_fail_noop = fix_c._dir.path().join("git-fail-noop");
        write_exec(
            &wrapper_fail_noop,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = push ]; then echo 'fatal: simulated' >&2; exit 128; fi; done\n'{git}' \"$@\"\n",
                git = real_git().display(),
            ),
        );
        let pusher_c = CandidateGitPusher::with_local_base(&fix_c.github)
            .with_git_binary(wrapper_fail_noop)
            .with_token(SENTINEL_TOKEN);
        let err = pusher_c
            .push_candidate(req(&fix_c, "lead/job", &fix_c.c2_sha, &fix_c.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::AmbiguousTransport);
        assert!(err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix_c.base_sha.clone()),
                candidate_sha: None,
            })
        );

        // Case D: server hook rejects push with porcelain '!' -> PushRejected with observed_tips.
        let fix_d = setup_fixture();
        fs::create_dir_all(fix_d.remote.join("hooks")).unwrap();
        write_exec(
            &fix_d.remote.join("hooks/pre-receive"),
            "#!/bin/sh\necho 'hook refused' >&2\nexit 1\n",
        );
        let pusher_d =
            CandidateGitPusher::with_local_base(&fix_d.github).with_token(SENTINEL_TOKEN);
        let err = pusher_d
            .push_candidate(req(&fix_d, "lead/job", &fix_d.c2_sha, &fix_d.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::PushRejected);
        assert!(err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix_d.base_sha.clone()),
                candidate_sha: None,
            })
        );

        // Case E: concurrent diverged commit created between preflight and push -> CandidateConflict.
        let fix_e = setup_fixture();
        let wrapper_race = fix_e._dir.path().join("git-race");
        write_exec(
            &wrapper_race,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = push ]; then\n    '{git}' -C '{repo}' push --force '{remote}' '{foreign}:refs/heads/lead/job' >/dev/null 2>&1\n    break\n  fi\ndone\n'{git}' \"$@\"\n",
                git = real_git().display(),
                repo = fix_e.repo.display(),
                remote = fix_e.remote.display(),
                foreign = fix_e.unrelated_sha,
            ),
        );
        let pusher_e = CandidateGitPusher::with_local_base(&fix_e.github)
            .with_git_binary(wrapper_race)
            .with_token(SENTINEL_TOKEN);
        let err = pusher_e
            .push_candidate(req(&fix_e, "lead/job", &fix_e.c2_sha, &fix_e.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::CandidateConflict);
        assert!(err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix_e.base_sha.clone()),
                candidate_sha: Some(fix_e.unrelated_sha.clone()),
            })
        );
        assert_eq!(
            git_ok(&fix_e.remote, &["rev-parse", "refs/heads/lead/job"]),
            fix_e.unrelated_sha
        );

        // Case F: main moves during push -> BaselineMismatch.
        let fix_f = setup_fixture();
        let wrapper_main_race = fix_f._dir.path().join("git-main-race");
        write_exec(
            &wrapper_main_race,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = push ]; then\n    '{git}' -C '{repo}' push '{remote}' '{moved}:refs/heads/main' >/dev/null 2>&1\n    break\n  fi\ndone\n'{git}' \"$@\"\n",
                git = real_git().display(),
                repo = fix_f.repo.display(),
                remote = fix_f.remote.display(),
                moved = fix_f.c1_sha,
            ),
        );
        let pusher_f = CandidateGitPusher::with_local_base(&fix_f.github)
            .with_git_binary(wrapper_main_race)
            .with_token(SENTINEL_TOKEN);
        let err = pusher_f
            .push_candidate(req(&fix_f, "lead/job", &fix_f.c2_sha, &fix_f.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::BaselineMismatch);
        assert!(err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix_f.c1_sha.clone()),
                candidate_sha: Some(fix_f.c2_sha.clone()),
            })
        );

        // Case G: ancestor created between preflight and push must NOT be fast-forwarded -> CandidateConflict, remote stays at c1.
        let fix_g = setup_fixture();
        let wrapper_ff_race = fix_g._dir.path().join("git-ff-race");
        write_exec(
            &wrapper_ff_race,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = push ]; then\n    '{git}' -C '{repo}' push '{remote}' '{ancestor}:refs/heads/lead/job' >/dev/null 2>&1\n    break\n  fi\ndone\n'{git}' \"$@\"\n",
                git = real_git().display(),
                repo = fix_g.repo.display(),
                remote = fix_g.remote.display(),
                ancestor = fix_g.c1_sha,
            ),
        );
        let pusher_g = CandidateGitPusher::with_local_base(&fix_g.github)
            .with_git_binary(wrapper_ff_race)
            .with_token(SENTINEL_TOKEN);
        let ff_err = pusher_g
            .push_candidate(req(&fix_g, "lead/job", &fix_g.c2_sha, &fix_g.base_sha))
            .await
            .unwrap_err();
        assert_eq!(ff_err.kind, CandidatePushErrorKind::CandidateConflict);
        assert!(ff_err.push_attempted);
        assert_eq!(
            ff_err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix_g.base_sha.clone()),
                candidate_sha: Some(fix_g.c1_sha.clone()),
            })
        );
        assert_eq!(
            git_ok(&fix_g.remote, &["rev-parse", "refs/heads/lead/job"]),
            fix_g.c1_sha
        );
        assert_eq!(
            remote_refs(&fix_g.remote),
            vec![
                ("refs/heads/lead/job".to_owned(), fix_g.c1_sha.clone()),
                ("refs/heads/main".to_owned(), fix_g.base_sha.clone()),
            ]
        );

        // Case I: same SHA created between preflight and push still recovers as Reconciled without rewriting.
        let fix_i = setup_fixture();
        let argv_i = fix_i._dir.path().join("argv-same-sha.log");
        let wrapper_same_sha = fix_i._dir.path().join("git-same-sha-race");
        write_exec(
            &wrapper_same_sha,
            &format!(
                "#!/bin/sh\nprintf 'ARGV:' >> '{argv}'\nfor a in \"$@\"; do printf ' [%s]' \"$a\" >> '{argv}'; done\nprintf '\\n' >> '{argv}'\nfor a in \"$@\"; do\n  if [ \"$a\" = push ]; then\n    '{git}' -C '{repo}' push '{remote}' '{same}:refs/heads/lead/job' >/dev/null 2>&1\n    break\n  fi\ndone\n'{git}' \"$@\"\n",
                argv = argv_i.display(),
                git = real_git().display(),
                repo = fix_i.repo.display(),
                remote = fix_i.remote.display(),
                same = fix_i.c2_sha,
            ),
        );
        let pusher_i = CandidateGitPusher::with_local_base(&fix_i.github)
            .with_git_binary(wrapper_same_sha)
            .with_token(SENTINEL_TOKEN);
        let same_outcome = pusher_i
            .push_candidate(req(&fix_i, "lead/job", &fix_i.c2_sha, &fix_i.base_sha))
            .await
            .unwrap();
        assert_eq!(same_outcome.status, CandidatePushStatus::Reconciled);
        assert!(same_outcome.push_attempted);
        assert_eq!(same_outcome.remote_main_sha, fix_i.base_sha);
        assert_eq!(same_outcome.remote_candidate_sha, fix_i.c2_sha);
        assert_eq!(
            git_ok(&fix_i.remote, &["rev-parse", "refs/heads/lead/job"]),
            fix_i.c2_sha
        );
        let pushes_i = count_subcommand(&argv_i, "push");
        let repeat_i = pusher_i
            .push_candidate(req(&fix_i, "lead/job", &fix_i.c2_sha, &fix_i.base_sha))
            .await
            .unwrap();
        assert_eq!(repeat_i.status, CandidatePushStatus::AlreadyPublished);
        assert!(!repeat_i.push_attempted);
        assert_eq!(count_subcommand(&argv_i, "push"), pushes_i);

        // Case J: ancestor created after pre-push advertisement (before receive-pack ref lock)
        // is rejected by receive-pack compare-and-swap -> CandidateConflict, remote stays at c1.
        let fix_j = setup_fixture();
        // Seed c1 objects into the disposable bare remote on a separate fixture ref.
        git_ok(
            &fix_j.repo,
            &[
                "push",
                fix_j.remote.to_str().unwrap(),
                &format!("{}:refs/heads/fixture-seed", fix_j.c1_sha),
            ],
        );
        fs::create_dir_all(fix_j.remote.join("hooks")).unwrap();
        write_exec(
            &fix_j.remote.join("hooks/pre-receive"),
            &format!(
                "#!/bin/sh\nunset GIT_QUARANTINE_PATH\n'{git}' -C '{remote}' update-ref refs/heads/lead/job '{ancestor}' 0000000000000000000000000000000000000000\nexit 0\n",
                git = real_git().display(),
                remote = fix_j.remote.display(),
                ancestor = fix_j.c1_sha,
            ),
        );
        let pusher_j =
            CandidateGitPusher::with_local_base(&fix_j.github).with_token(SENTINEL_TOKEN);
        let cas_err = pusher_j
            .push_candidate(req(&fix_j, "lead/job", &fix_j.c2_sha, &fix_j.base_sha))
            .await
            .unwrap_err();
        assert_eq!(cas_err.kind, CandidatePushErrorKind::CandidateConflict);
        assert!(cas_err.push_attempted);
        assert_eq!(
            cas_err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix_j.base_sha.clone()),
                candidate_sha: Some(fix_j.c1_sha.clone()),
            })
        );
        assert_eq!(
            git_ok(&fix_j.remote, &["rev-parse", "refs/heads/lead/job"]),
            fix_j.c1_sha
        );

        // Case H: missing remote fails preflight with push_attempted=false and no token leak.
        let err = pusher_d
            .push_candidate(CandidatePushRequest {
                target: PublishTarget::for_tests("org/missing"),
                repo_path: fix_d.repo.clone(),
                lead_branch: "lead/job".to_owned(),
                expected_sha: fix_d.c2_sha.clone(),
                expected_base_sha: fix_d.base_sha.clone(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::TransportUnavailable);
        assert!(!err.push_attempted);
        assert!(!format!("{err} {err:?}").contains(SENTINEL_TOKEN));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn bounds_timeout_output_size_protocol_anomalies_and_repo_git_binary() {
        let fix = setup_fixture();

        // Reject git binary inside repo_path.
        let inside_git = fix.repo.join("fake-git");
        write_exec(&inside_git, "#!/bin/sh\nexit 0\n");
        let bad_git_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(inside_git)
            .with_token(SENTINEL_TOKEN);
        let err = bad_git_pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::InvalidInput);
        assert!(!err.push_attempted);

        // Hanging ls-remote blocked on FIFO (zero sleep in Rust test code) hits timeout.
        let fifo = fix._dir.path().join("hang.fifo");
        let mk = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(mk.success());
        let wrapper_hang_ls = fix._dir.path().join("git-hang-ls");
        write_exec(
            &wrapper_hang_ls,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = ls-remote ]; then read _ < '{fifo}'; exit 0; fi; done\n'{git}' \"$@\"\n",
                fifo = fifo.display(),
                git = real_git().display(),
            ),
        );
        let hang_ls_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper_hang_ls)
            .with_timeout(Duration::from_millis(150))
            .with_token(SENTINEL_TOKEN);
        let err = hang_ls_pusher
            .read_remote_tips(&PublishTarget::for_tests("org/repo"), &fix.repo, "lead/job")
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::TimedOut);
        assert!(!err.push_attempted);

        // Hanging push blocked on FIFO hits timeout; read-back sees no candidate -> AmbiguousTransport.
        let wrapper_hang_push = fix._dir.path().join("git-hang-push");
        write_exec(
            &wrapper_hang_push,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = push ]; then read _ < '{fifo}'; exit 0; fi; done\n'{git}' \"$@\"\n",
                fifo = fifo.display(),
                git = real_git().display(),
            ),
        );
        let hang_push_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper_hang_push)
            .with_timeout(Duration::from_millis(150))
            .with_token(SENTINEL_TOKEN);
        let err = hang_push_pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::AmbiguousTransport);
        assert!(err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix.base_sha.clone()),
                candidate_sha: None,
            })
        );

        // Oversized ls-remote stdout triggers OutputLimitExceeded (pure POSIX shell; PATH holds only wrapper dir).
        let wrapper_big = fix._dir.path().join("git-big");
        write_exec(
            &wrapper_big,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = ls-remote ]; then s='aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'; i=0; while [ $i -lt 64 ]; do printf '%s' \"$s\"; i=$((i + 1)); done; exit 0; fi; done\n'{git}' \"$@\"\n",
                git = real_git().display(),
            ),
        );
        let big_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper_big)
            .with_max_output_bytes(512)
            .with_token(SENTINEL_TOKEN);
        let err = big_pusher
            .read_remote_tips(&PublishTarget::for_tests("org/repo"), &fix.repo, "lead/job")
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::OutputLimitExceeded);

        // Unexpected/duplicate/malformed ls-remote lines return ProtocolError.
        for bad_out in [
            format!("{}\trefs/heads/other\n", fix.base_sha),
            format!(
                "{}\trefs/heads/main\n{}\trefs/heads/main\n",
                fix.base_sha, fix.base_sha
            ),
            "not-an-oid\trefs/heads/main\n".to_owned(),
        ] {
            let wrapper_bad = fix._dir.path().join("git-bad-proto");
            write_exec(
                &wrapper_bad,
                &format!(
                    "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = ls-remote ]; then printf '{out}'; exit 0; fi; done\n'{git}' \"$@\"\n",
                    out = bad_out.replace('\n', "\\n").replace('\t', "\\t"),
                    git = real_git().display(),
                ),
            );
            let bad_pusher = CandidateGitPusher::with_local_base(&fix.github)
                .with_git_binary(wrapper_bad)
                .with_token(SENTINEL_TOKEN);
            let err = bad_pusher
                .read_remote_tips(&PublishTarget::for_tests("org/repo"), &fix.repo, "lead/job")
                .await
                .unwrap_err();
            assert_eq!(
                err.kind,
                CandidatePushErrorKind::ProtocolError,
                "{bad_out:?}"
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn create_only_pre_push_hook_fails_closed_and_detects_bypass() {
        use std::io::Write;
        use std::process::Stdio;

        assert!(!CREATE_ONLY_PRE_PUSH_HOOK.contains('\r'));
        assert_eq!(
            normalize_git_path_str(r"C:\Temp\space dir\push-hooks").unwrap(),
            "C:/Temp/space dir/push-hooks"
        );
        assert!(git_path_arg(Path::new("relative/hooks")).is_err());
        for bad in ["", "/tmp/bad\npath", "/tmp/bad\rpath", "/tmp/bad\0path"] {
            assert!(normalize_git_path_str(bad).is_err(), "{bad:?}");
        }

        let scratch = ScratchDir::create().unwrap();
        let hook_path = scratch.root.join("push-hooks/pre-push");
        assert!(hook_path.is_absolute());
        assert_eq!(
            fs::read(&hook_path).unwrap(),
            CREATE_ONLY_PRE_PUSH_HOOK.as_bytes()
        );
        assert_eq!(
            fs::metadata(&hook_path).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let zero = "0".repeat(40);
        let oid = "a".repeat(40);
        let old_oid = "b".repeat(40);
        let dest = "refs/heads/lead/job";
        let empty_bin = scratch.root.join("empty-bin");
        create_private_dir(&empty_bin).unwrap();

        let run_hook = |ref_env: Option<&str>,
                        oid_env: Option<&str>,
                        marker_path: Option<&Path>,
                        stdin_data: &str| {
            let mut cmd = Command::new(&hook_path);
            cmd.env_clear()
                .env("PATH", &empty_bin)
                .env("LC_ALL", "C")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Some(v) = ref_env {
                cmd.env(PRE_PUSH_EXPECTED_REF_ENV, v);
            }
            if let Some(v) = oid_env {
                cmd.env(PRE_PUSH_EXPECTED_OID_ENV, v);
            }
            if let Some(p) = marker_path {
                cmd.env(PRE_PUSH_MARKER_ENV, p);
            }
            let mut child = cmd.spawn().expect("spawn pre-push hook");
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(stdin_data.as_bytes())
                .unwrap();
            child.wait().expect("wait pre-push hook")
        };

        // Valid single create-only line with empty PATH succeeds and writes marker.
        let valid_marker = scratch.root.join("valid-marker");
        let valid_line = format!("{oid} {oid} {dest} {zero}\n");
        assert!(run_hook(Some(dest), Some(&oid), Some(&valid_marker), &valid_line).success());
        assert_eq!(
            read_hook_confirmation(&valid_marker),
            HookConfirmation::Allowed
        );
        // Pre-existing marker fails closed.
        assert!(!run_hook(Some(dest), Some(&oid), Some(&valid_marker), &valid_line).success());

        // Non-zero old OID, wrong ref/oid, extra/missing/CRLF/unterminated lines all fail closed.
        for bad_stdin in [
            String::new(),
            format!("{oid} {oid} {dest} {old_oid}\n"),
            format!("{oid} {oid} {dest} {oid}\n"),
            format!("{oid} {oid} refs/heads/main {zero}\n"),
            format!("{oid} {oid} refs/heads/lead/other {zero}\n"),
            format!("{old_oid} {oid} {dest} {zero}\n"),
            format!("{oid} {old_oid} {dest} {zero}\n"),
            format!("{oid} {oid} {dest} {zero}"),
            format!("{oid} {oid} {dest} {zero}\r\n"),
            format!("{oid} {oid} {dest} {zero} \n"),
            format!("{valid_line}{valid_line}"),
            format!("{valid_line}extra\n"),
        ] {
            let marker = scratch.root.join("bad-stdin-marker");
            assert!(
                !run_hook(Some(dest), Some(&oid), Some(&marker), &bad_stdin).success(),
                "expected hook rejection for {bad_stdin:?}"
            );
            assert!(
                !marker.exists(),
                "marker must not be written for {bad_stdin:?}"
            );
        }

        // Missing or malformed env vars fail closed.
        let bad_env_marker = scratch.root.join("bad-env-marker");
        let upper_oid = "A".repeat(40);
        for (r, o, m) in [
            (None, Some(oid.as_str()), Some(bad_env_marker.as_path())),
            (Some(dest), None, Some(bad_env_marker.as_path())),
            (Some(dest), Some(oid.as_str()), None),
            (
                Some("refs/heads/main"),
                Some(oid.as_str()),
                Some(bad_env_marker.as_path()),
            ),
            (
                Some("refs/heads/lead/"),
                Some(oid.as_str()),
                Some(bad_env_marker.as_path()),
            ),
            (
                Some(dest),
                Some(zero.as_str()),
                Some(bad_env_marker.as_path()),
            ),
            (
                Some(dest),
                Some(upper_oid.as_str()),
                Some(bad_env_marker.as_path()),
            ),
        ] {
            assert!(
                !run_hook(r, o, m, &valid_line).success(),
                "expected hook rejection for env ({r:?}, {o:?})"
            );
            assert!(!bad_env_marker.exists());
        }

        // Simulated hook bypass (--no-verify injected by wrapper) fails closed on both new branch
        // creation and fast-forward instead of reporting Pushed or Reconciled.
        let fix = setup_fixture();
        let wrapper_bypass = fix._dir.path().join("git-bypass");
        write_exec(
            &wrapper_bypass,
            &format!(
                "#!/bin/sh\nis_push=0\nfor a in \"$@\"; do\n  if [ \"$a\" = push ]; then is_push=1; break; fi\ndone\nif [ \"$is_push\" = 1 ]; then\n  count=$#\n  i=0\n  while [ $i -lt $count ]; do\n    arg=\"$1\"\n    shift\n    if [ \"$arg\" = push ]; then\n      set -- \"$@\" \"$arg\" --no-verify\n    else\n      set -- \"$@\" \"$arg\"\n    fi\n    i=$((i + 1))\n  done\nfi\nexec '{git}' \"$@\"\n",
                git = real_git().display(),
            ),
        );
        let bypass_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper_bypass)
            .with_token(SENTINEL_TOKEN);
        let new_branch_err = bypass_pusher
            .push_candidate(req(&fix, "lead/bypass-new", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(new_branch_err.kind, CandidatePushErrorKind::ProtocolError);
        assert!(new_branch_err.push_attempted);
        assert_eq!(
            new_branch_err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix.base_sha.clone()),
                candidate_sha: Some(fix.c2_sha.clone()),
            })
        );

        let wrapper_ff_bypass = fix._dir.path().join("git-ff-bypass");
        write_exec(
            &wrapper_ff_bypass,
            &format!(
                "#!/bin/sh\nis_push=0\nfor a in \"$@\"; do\n  if [ \"$a\" = push ]; then is_push=1; break; fi\ndone\nif [ \"$is_push\" = 1 ]; then\n  '{git}' -C '{repo}' push '{remote}' '{ancestor}:refs/heads/lead/bypass-ff' >/dev/null 2>&1\n  count=$#\n  i=0\n  while [ $i -lt $count ]; do\n    arg=\"$1\"\n    shift\n    if [ \"$arg\" = push ]; then\n      set -- \"$@\" \"$arg\" --no-verify\n    else\n      set -- \"$@\" \"$arg\"\n    fi\n    i=$((i + 1))\n  done\nfi\nexec '{git}' \"$@\"\n",
                git = real_git().display(),
                repo = fix.repo.display(),
                remote = fix.remote.display(),
                ancestor = fix.c1_sha,
            ),
        );
        let ff_bypass_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(wrapper_ff_bypass)
            .with_token(SENTINEL_TOKEN);
        let ff_bypass_err = ff_bypass_pusher
            .push_candidate(req(&fix, "lead/bypass-ff", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(ff_bypass_err.kind, CandidatePushErrorKind::ProtocolError);
        assert!(ff_bypass_err.push_attempted);
        assert_eq!(
            ff_bypass_err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix.base_sha.clone()),
                candidate_sha: Some(fix.c2_sha.clone()),
            })
        );
    }

    #[tokio::test]
    async fn guarded_push_runs_before_send_after_preflight_and_aborts_without_push() {
        use std::sync::atomic::AtomicBool;

        let fix = setup_fixture();
        let pusher = CandidateGitPusher::with_local_base(&fix.github).with_token(SENTINEL_TOKEN);
        let tip_of = |remote: &Path, name: &str| {
            remote_refs(remote)
                .into_iter()
                .find(|(r, _)| r == name)
                .map(|(_, oid)| oid)
        };

        // Case A: before_send refuses after ls-remote preflight on a fresh branch.
        let saw_check = Arc::new(AtomicBool::new(false));
        let saw_check_cb = saw_check.clone();
        let remote_for_cb = fix.remote.clone();
        let err = pusher
            .push_candidate_guarded(
                req(&fix, "lead/guarded-abort", &fix.c2_sha, &fix.base_sha),
                Arc::new(move || {
                    saw_check_cb.store(true, Ordering::SeqCst);
                    assert!(remote_refs(&remote_for_cb)
                        .into_iter()
                        .all(|(r, _)| r != "refs/heads/lead/guarded-abort"));
                    Err(CandidatePushError::after_push(
                        CandidatePushErrorKind::InvalidInput,
                        "refused by host",
                        None,
                    ))
                }),
            )
            .await
            .unwrap_err();
        assert!(saw_check.load(Ordering::SeqCst));
        assert_eq!(err.kind, CandidatePushErrorKind::InvalidInput);
        assert!(
            !err.push_attempted,
            "before_send refusal must always report push_attempted=false"
        );
        assert_eq!(tip_of(&fix.remote, "refs/heads/lead/guarded-abort"), None);
        assert_eq!(
            tip_of(&fix.remote, REMOTE_MAIN_REF),
            Some(fix.base_sha.clone())
        );

        // Case B: guarded push succeeds when before_send approves.
        let approved = pusher
            .push_candidate_guarded(
                req(&fix, "lead/guarded-ok", &fix.c2_sha, &fix.base_sha),
                Arc::new(|| Ok(())),
            )
            .await
            .unwrap();
        assert_eq!(approved.status, CandidatePushStatus::Pushed);
        assert!(approved.push_attempted);
        assert_eq!(
            tip_of(&fix.remote, "refs/heads/lead/guarded-ok"),
            Some(fix.c2_sha.clone())
        );

        // Case C: before_send refusal also blocks AlreadyPublished on repeat.
        let repeat_err = pusher
            .push_candidate_guarded(
                req(&fix, "lead/guarded-ok", &fix.c2_sha, &fix.base_sha),
                Arc::new(|| {
                    Err(CandidatePushError::preflight(
                        CandidatePushErrorKind::InvalidInput,
                        "revoked during preflight",
                    ))
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(repeat_err.kind, CandidatePushErrorKind::InvalidInput);
        assert!(!repeat_err.push_attempted);

        // Case D: repeat succeeds as AlreadyPublished once before_send approves.
        let repeat_ok = pusher
            .push_candidate_guarded(
                req(&fix, "lead/guarded-ok", &fix.c2_sha, &fix.base_sha),
                Arc::new(|| Ok(())),
            )
            .await
            .unwrap();
        assert_eq!(repeat_ok.status, CandidatePushStatus::AlreadyPublished);
        assert!(!repeat_ok.push_attempted);
    }

    #[tokio::test]
    async fn publishes_candidate_and_enforces_safeguards_without_unix_wrappers() {
        assert!(!CREATE_ONLY_PRE_PUSH_HOOK.contains('\r'));
        assert_eq!(
            normalize_git_path_str(r"C:\Temp\space dir\push-hooks").unwrap(),
            "C:/Temp/space dir/push-hooks"
        );
        assert!(git_path_arg(Path::new("relative/hooks")).is_err());
        for bad in ["", "/tmp/bad\npath", "/tmp/bad\rpath", "/tmp/bad\0path"] {
            assert!(normalize_git_path_str(bad).is_err(), "{bad:?}");
        }

        let fix = setup_fixture();
        let pusher = CandidateGitPusher::with_local_base(&fix.github).with_token(SENTINEL_TOKEN);
        let local_url = pusher
            .remote_url(&PublishTarget::for_tests("org/repo"))
            .unwrap();
        assert!(
            local_url.starts_with("file:///")
                && local_url.contains("space%20root")
                && local_url.ends_with("/org/repo.git"),
            "unexpected local url: {local_url}"
        );

        // Local lead/job points to c3 while request pins c2.
        assert_eq!(
            git_ok(&fix.repo, &["rev-parse", "refs/heads/lead/job"]),
            fix.c3_sha
        );

        // Actual create-only candidate publish through real Git and the sh pre-push hook.
        let outcome = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap();
        assert_eq!(outcome.status, CandidatePushStatus::Pushed);
        assert!(outcome.push_attempted);
        assert_eq!(outcome.repo_slug, "org/repo");
        assert_eq!(outcome.lead_branch, "lead/job");
        assert_eq!(outcome.candidate_ref, "refs/heads/lead/job");
        assert_eq!(outcome.remote_main_sha, fix.base_sha);
        assert_eq!(outcome.remote_candidate_sha, fix.c2_sha);

        // Bare remote read-back contains only unchanged main and pinned c2 (no c3, tags, or lead/other).
        let expected_refs = vec![
            ("refs/heads/lead/job".to_owned(), fix.c2_sha.clone()),
            ("refs/heads/main".to_owned(), fix.base_sha.clone()),
        ];
        assert_eq!(remote_refs(&fix.remote), expected_refs);
        let read_back = pusher
            .read_remote_tips(&PublishTarget::for_tests("org/repo"), &fix.repo, "lead/job")
            .await
            .unwrap();
        assert_eq!(
            read_back,
            CandidateRemoteTips {
                main_sha: Some(fix.base_sha.clone()),
                candidate_sha: Some(fix.c2_sha.clone()),
            }
        );

        // Exact-SHA repeat reconciles as AlreadyPublished without modifying the bare remote.
        let repeat = pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap();
        assert_eq!(repeat.status, CandidatePushStatus::AlreadyPublished);
        assert!(!repeat.push_attempted);
        assert_eq!(repeat.remote_main_sha, fix.base_sha);
        assert_eq!(repeat.remote_candidate_sha, fix.c2_sha);
        assert_eq!(remote_refs(&fix.remote), expected_refs);

        // Invalid inputs and malformed credentials fail preflight without leaking tokens.
        for bad_branch in ["main", "feat/x", "refs/heads/lead/job", "lead/a..b"] {
            let err = pusher
                .push_candidate(req(&fix, bad_branch, &fix.c2_sha, &fix.base_sha))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::InvalidInput);
            assert!(!err.push_attempted);
        }
        for (sha, base) in [
            (fix.c2_sha[..12].to_owned(), fix.base_sha.clone()),
            (fix.c2_sha.to_ascii_uppercase(), fix.base_sha.clone()),
            (fix.base_sha.clone(), fix.base_sha.clone()),
            (fix.c2_sha.clone(), fix.base_sha[..12].to_owned()),
        ] {
            let err = pusher
                .push_candidate(req(&fix, "lead/job", &sha, &base))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::InvalidInput);
            assert!(!err.push_attempted);
        }
        for bad_tok in ["", "tok\nurl=https://evil.invalid", "tok\rbad", "tok\0bad"] {
            let bad_pusher = CandidateGitPusher::with_local_base(&fix.github).with_token(bad_tok);
            let err = bad_pusher
                .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::CredentialUnavailable);
            assert!(!err.push_attempted);
            assert!(!format!("{err} {err:?}").contains("tok"));
        }

        // Reject a configured git binary placed inside the source repository.
        let inside_git = fix.repo.join("fake-git");
        fs::write(&inside_git, "").unwrap();
        let bad_git_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_git_binary(inside_git)
            .with_token(SENTINEL_TOKEN);
        let err = bad_git_pusher
            .push_candidate(req(&fix, "lead/job", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::InvalidInput);
        assert!(!err.push_attempted);

        // Real ls-remote output exceeds a 32-byte limit (rev-parse --git-common-dir outputs ".git\n").
        let small_out_pusher = CandidateGitPusher::with_local_base(&fix.github)
            .with_max_output_bytes(32)
            .with_token(SENTINEL_TOKEN);
        let err = small_out_pusher
            .read_remote_tips(&PublishTarget::for_tests("org/repo"), &fix.repo, "lead/job")
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::OutputLimitExceeded);
        assert!(!err.push_attempted);

        // Local ancestry and commit-type checks refuse unrelated, tag, and missing OIDs.
        let err = pusher
            .push_candidate(req(&fix, "lead/check", &fix.unrelated_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::LocalAncestryInvalid);
        assert!(!err.push_attempted);
        let err = pusher
            .push_candidate(req(&fix, "lead/check", &fix.tag_oid, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::LocalCommitMissing);
        assert!(!err.push_attempted);
        let err = pusher
            .push_candidate(req(&fix, "lead/check", &"f".repeat(40), &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::LocalCommitMissing);
        assert!(!err.push_attempted);

        // Existing different remote candidate is refused even when fast-forwardable.
        for existing in [&fix.unrelated_sha, &fix.c1_sha, &fix.c3_sha] {
            git_ok(
                &fix.repo,
                &[
                    "push",
                    "--force",
                    fix.remote.to_str().unwrap(),
                    &format!("{existing}:refs/heads/lead/conflict"),
                ],
            );
            let err = pusher
                .push_candidate(req(&fix, "lead/conflict", &fix.c2_sha, &fix.base_sha))
                .await
                .unwrap_err();
            assert_eq!(err.kind, CandidatePushErrorKind::CandidateConflict);
            assert!(!err.push_attempted);
            assert_eq!(
                err.observed_tips,
                Some(CandidateRemoteTips {
                    main_sha: Some(fix.base_sha.clone()),
                    candidate_sha: Some(existing.clone()),
                })
            );
            assert_eq!(
                git_ok(&fix.remote, &["rev-parse", "refs/heads/lead/conflict"]),
                *existing
            );
        }

        // Stale remote main and missing remote main fail preflight without pushing.
        git_ok(
            &fix.repo,
            &[
                "push",
                fix.remote.to_str().unwrap(),
                &format!("{}:refs/heads/main", fix.c1_sha),
            ],
        );
        let err = pusher
            .push_candidate(req(&fix, "lead/stale", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::BaselineMismatch);
        assert!(!err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: Some(fix.c1_sha.clone()),
                candidate_sha: None,
            })
        );
        git_ok(&fix.remote, &["update-ref", "-d", "refs/heads/main"]);
        let err = pusher
            .push_candidate(req(&fix, "lead/stale", &fix.c2_sha, &fix.base_sha))
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::BaselineMissing);
        assert!(!err.push_attempted);
        assert_eq!(
            err.observed_tips,
            Some(CandidateRemoteTips {
                main_sha: None,
                candidate_sha: None,
            })
        );

        // Missing remote repo fails preflight without leaking the token.
        let err = pusher
            .push_candidate(CandidatePushRequest {
                target: PublishTarget::for_tests("org/missing"),
                repo_path: fix.repo.clone(),
                lead_branch: "lead/missing".to_owned(),
                expected_sha: fix.c2_sha.clone(),
                expected_base_sha: fix.base_sha.clone(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind, CandidatePushErrorKind::TransportUnavailable);
        assert!(!err.push_attempted);
        assert!(!format!("{err} {err:?}").contains(SENTINEL_TOKEN));
    }
}
