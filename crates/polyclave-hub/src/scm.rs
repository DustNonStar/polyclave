mod ci;
mod ci_evidence;
pub use ci::{CandidateCi, CheckSource, RequiredCheck};
pub use ci_evidence::{
    CandidateChecksEvidence, CandidateCiEvidence, CandidateCiRequest, CheckEvidence, CiEvidenceGap,
    CiEvidenceScope, CiGapKind, VerifiedTips, WorkflowJobEvidence, WorkflowRunEvidence,
};
use futures_util::StreamExt;
use polyclave_proto::ScmPolicy;
use reqwest::{header, Client, Method, StatusCode};
use serde::{Deserialize, Serialize};
use std::{fmt, future::Future, pin::Pin};
use zeroize::Zeroizing;

pub(crate) mod publication;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Whether a value can safely identify a Git branch in a GitHub API path.
pub fn valid_branch_name(name: &str) -> bool {
    !name.is_empty()
        && name != "HEAD"
        && !name.starts_with('/')
        && !name.ends_with('/')
        && !name.starts_with('-')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.ends_with('.')
        && !name
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
        && !name.chars().any(|c| {
            c.is_control() || c == ' ' || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        })
}

const DEFAULT_REST_BASE_URL: &str = "https://api.github.com";
const DEFAULT_GRAPHQL_URL: &str = "https://api.github.com/graphql";
const GITHUB_API_VERSION: &str = "2022-11-28";

/// Secret bearer token stored in zeroizing memory and redacted from Debug/Display.
#[derive(Clone)]
pub struct SecretToken(Zeroizing<String>);

impl SecretToken {
    pub fn new(token: impl Into<String>) -> Self {
        Self(Zeroizing::new(token.into()))
    }

    pub(crate) fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ScmError {
    #[error("base_branch must be a branch name")]
    InvalidBranchName,
    #[error("existing branch protection has no required reviews")]
    ProtectionWithoutReviews,
    #[error("GitHub refused branch protection")]
    ProtectionForbidden { plan: bool },
    #[error("invalid repository slug '{0}' (expected owner/repo)")]
    InvalidRepoSlug(String),
    #[error("empty GitHub credential for {0}")]
    EmptyToken(&'static str),
    #[error("bot account and reviewer account must be distinct (both resolved to '{login}')")]
    SameBotAndReviewerAccount { login: String },
    #[error("GitHub transport error during {op}")]
    Transport { op: &'static str },
    #[error("GitHub API returned HTTP {status} during {op}: {message}")]
    Http {
        op: &'static str,
        status: u16,
        message: String,
    },
    #[error("GitHub GraphQL error during {op}: {message}")]
    GraphQl { op: &'static str, message: String },
    #[error("GitHub API returned an invalid response during {op}")]
    InvalidResponse { op: &'static str },
}

impl ScmError {
    fn read_only(message: String) -> Self {
        Self::Http {
            op: "read-only request",
            status: 400,
            message,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GitHubConfig {
    pub rest_base_url: String,
    pub graphql_url: String,
    pub bot_token: SecretToken,
    pub reviewer_token: Option<SecretToken>,
}

impl GitHubConfig {
    pub fn new(bot_token: SecretToken, reviewer_token: Option<SecretToken>) -> Self {
        Self {
            rest_base_url: DEFAULT_REST_BASE_URL.to_owned(),
            graphql_url: DEFAULT_GRAPHQL_URL.to_owned(),
            bot_token,
            reviewer_token,
        }
    }

    pub fn with_base_urls(
        mut self,
        rest_base_url: impl Into<String>,
        graphql_url: impl Into<String>,
    ) -> Self {
        self.rest_base_url = rest_base_url.into().trim_end_matches('/').to_owned();
        self.graphql_url = graphql_url.into().trim_end_matches('/').to_owned();
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PreflightReport {
    pub bot_login: String,
    pub reviewer_login: String,
    pub default_branch: String,
    pub branch_protected: bool,
    pub approval_required: bool,
    pub required_approving_review_count: u32,
    pub squash_merge_allowed: bool,
    pub merge_commit_allowed: bool,
    pub rebase_merge_allowed: bool,
    pub auto_merge_allowed: bool,
    pub passed: bool,
    pub issues: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OpenPrRequest {
    pub repo_slug: String,
    pub head_branch: String,
    pub base_branch: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestInfo {
    pub number: u64,
    pub node_id: String,
    pub head_sha: String,
    pub state: String,
    pub html_url: String,
    pub created: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ReviewEvent {
    Approve,
    RequestChanges,
    Comment,
}

impl ReviewEvent {
    fn as_github_str(self) -> &'static str {
        match self {
            Self::Approve => "APPROVE",
            Self::RequestChanges => "REQUEST_CHANGES",
            Self::Comment => "COMMENT",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SubmitReviewRequest {
    pub scm_policy: ScmPolicy,
    pub repo_slug: String,
    pub pr_number: u64,
    pub reviewed_sha: String,
    pub vendor: String,
    pub model: String,
    pub event: ReviewEvent,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SubmittedReview {
    pub id: u64,
    pub commit_id: String,
    pub state: String,
    pub html_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PrBase {
    pub repo_slug: String,
    pub branch: String,
    pub sha: String,
}

#[cfg(test)]
impl PrBase {
    pub(crate) fn fixture() -> Self {
        Self {
            repo_slug: "org/repo".into(),
            branch: "main".into(),
            sha: "advanced".into(),
        }
    }
}

/// A positive merge response, already bound to the requested node and reviewed head.
/// The target commit can differ from that head (notably after a squash).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeReceipt {
    pub number: u64,
    pub repo_slug: String,
    pub base_branch: String,
    pub merged_sha: String,
}

#[cfg(test)]
impl MergeReceipt {
    pub(crate) fn fixture(number: u64) -> Self {
        Self {
            number,
            repo_slug: "org/repo".into(),
            base_branch: "main".into(),
            merged_sha: "f".repeat(40),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PrState {
    /// Absent on incomplete/legacy reads, never a match for a reviewed target.
    #[serde(default)]
    pub base: Option<PrBase>,
    /// GitHub may also return a test merge SHA on an open PR; never use this alone.
    #[serde(default)]
    pub merge_commit_sha: Option<String>,
    pub number: u64,
    pub node_id: String,
    pub state: String,
    pub merged: bool,
    #[serde(default)]
    pub merged_by: Option<String>,
    pub mergeable: Option<bool>,
    pub mergeable_state: Option<String>,
    #[serde(default)]
    pub merge_state_status: Option<String>,
    pub head_sha: String,
    pub auto_merge_enabled: bool,
    pub html_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CheckRunInfo {
    pub source: CheckSource,
    pub id: u64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub html_url: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PrCommentInfo {
    pub id: u64,
    pub author_login: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PrReviewInfo {
    pub id: u64,
    pub author_login: String,
    pub state: String,
    pub commit_id: Option<String>,
    pub body: String,
    pub submitted_at: Option<String>,
    pub is_agent_reviewer: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PrChecksAndComments {
    pub check_runs: Vec<CheckRunInfo>,
    /// `true` only after reading all Check Run and commit status pages. A partial
    /// list may be missing the one failing check, so it is never treated as a
    /// complete set of evidence for a SHA.
    pub checks_complete: bool,
    pub comments: Vec<PrCommentInfo>,
    pub reviews: Vec<PrReviewInfo>,
}

pub fn format_agent_reviewer_marker(vendor: &str, model: &str, sha: &str) -> String {
    format!("[agent-reviewer · {vendor}/{model} · {sha}]")
}

pub fn is_agent_reviewer_marker(body: &str) -> bool {
    body.contains("[agent-reviewer · ")
}

pub struct ProtectionOutcome {
    pub required_approving_review_count: u32,
}

pub trait ScmClient: Send + Sync {
    /// The default cannot authorize a merge: supporting PR reads alone is not
    /// evidence that every applicable check was loaded.
    fn candidate_ci<'a>(
        &'a self,
        _repo: &'a str,
        _base: &'a str,
        _head: &'a str,
    ) -> BoxFuture<'a, Result<CandidateCi, ScmError>> {
        Box::pin(async { Err(ScmError::InvalidResponse { op: "candidate_ci" }) })
    }

    /// Read exact candidate CI evidence for a repository, baseline branch, lead
    /// branch, and full candidate SHA without classifying pass/fail. The default
    /// fails closed.
    fn candidate_ci_evidence<'a>(
        &'a self,
        _req: &'a CandidateCiRequest,
    ) -> BoxFuture<'a, Result<CandidateCiEvidence, ScmError>> {
        Box::pin(async {
            Err(ScmError::InvalidResponse {
                op: "candidate_ci_evidence",
            })
        })
    }

    fn read_branch_data<'a>(
        &'a self,
        _repo: &'a str,
        _tool: &'a str,
        _args: &'a serde_json::Value,
    ) -> BoxFuture<'a, Result<serde_json::Value, ScmError>> {
        Box::pin(async {
            Err(ScmError::read_only(
                "GitHub read-only tools are unavailable".into(),
            ))
        })
    }
    fn apply_branch_protection<'a>(
        &'a self,
        _repo: &'a str,
        _base: &'a str,
    ) -> BoxFuture<'a, Result<ProtectionOutcome, ScmError>> {
        Box::pin(async {
            Err(ScmError::InvalidResponse {
                op: "apply_branch_protection",
            })
        })
    }
    fn has_reviewer_token(&self) -> bool {
        false
    }

    fn preflight_designated_merger<'a>(
        &'a self,
        repo: &'a str,
        base: &'a str,
        _login: &'a str,
    ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
        self.preflight_repo(repo, base, ScmPolicy::DesignatedMerger)
    }

    fn request_reviewers<'a>(
        &'a self,
        _repo: &'a str,
        _number: u64,
        _logins: &'a [String],
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async { Ok(()) })
    }

    fn comment_on_pr<'a>(
        &'a self,
        _repo: &'a str,
        _number: u64,
        _body: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async { Ok(()) })
    }

    fn preflight_repo<'a>(
        &'a self,
        repo_slug: &'a str,
        base_branch: &'a str,
        policy: ScmPolicy,
    ) -> BoxFuture<'a, Result<PreflightReport, ScmError>>;

    fn open_or_find_pr<'a>(
        &'a self,
        req: OpenPrRequest,
    ) -> BoxFuture<'a, Result<PullRequestInfo, ScmError>>;

    fn submit_review<'a>(
        &'a self,
        req: SubmitReviewRequest,
    ) -> BoxFuture<'a, Result<SubmittedReview, ScmError>>;

    fn enable_auto_merge<'a>(
        &'a self,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>>;

    /// Success is evidence that this exact PR's auto-merge request is off.
    /// A refusal, missing field or ambiguous response is never success.
    fn disable_auto_merge<'a>(&'a self, pr_node_id: &'a str)
        -> BoxFuture<'a, Result<(), ScmError>>;

    /// Return a receipt only on positive proof for this PR node at this head.
    fn merge_pull_request<'a>(
        &'a self,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<MergeReceipt, ScmError>>;

    fn merge_single_account<'a>(
        &'a self,
        _repo_slug: &'a str,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<MergeReceipt, ScmError>> {
        self.merge_pull_request(pr_node_id, expected_head_oid)
    }

    fn get_pr_merge_state_status<'a>(
        &'a self,
        _pr_node_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, ScmError>> {
        Box::pin(async { Ok(None) })
    }

    fn get_pr_review_decision<'a>(
        &'a self,
        _id: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, ScmError>> {
        Box::pin(async { Ok(None) })
    }

    fn get_pr_state<'a>(
        &'a self,
        repo_slug: &'a str,
        pr_number: u64,
    ) -> BoxFuture<'a, Result<PrState, ScmError>>;

    fn list_pr_checks_and_comments<'a>(
        &'a self,
        repo_slug: &'a str,
        pr_number: u64,
        head_sha: &'a str,
    ) -> BoxFuture<'a, Result<PrChecksAndComments, ScmError>>;
}

pub struct GitHubScmClient {
    http: Client,
    config: GitHubConfig,
}

impl fmt::Debug for GitHubScmClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubScmClient")
            .field("config", &self.config)
            .finish()
    }
}

impl GitHubScmClient {
    async fn readonly_response(
        &self,
        request: reqwest::RequestBuilder,
        op: &'static str,
        limit: usize,
    ) -> Result<(StatusCode, header::HeaderMap, Vec<u8>, bool), ScmError> {
        let response = request
            .send()
            .await
            .map_err(|_| ScmError::Transport { op })?;
        let status = response.status();
        let headers = response.headers().clone();
        let mut stream = response.bytes_stream();
        let mut bytes = Vec::new();
        let mut truncated = false;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| ScmError::Transport { op })?;
            let remaining = limit.saturating_sub(bytes.len());
            if chunk.len() > remaining {
                bytes.extend_from_slice(&chunk[..remaining]);
                truncated = true;
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((status, headers, bytes, truncated))
    }

    fn readonly_request(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}{}", self.config.rest_base_url, path))
            .timeout(std::time::Duration::from_secs(20))
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .bearer_auth(self.config.bot_token.expose())
    }

    async fn readonly_json(
        &self,
        path: &str,
        op: &'static str,
    ) -> Result<serde_json::Value, ScmError> {
        let (status, _, bytes, truncated) = self
            .readonly_response(self.readonly_request(path), op, 2 * 1024 * 1024)
            .await?;
        if !status.is_success() {
            let mut message = self.sanitize_error_body(&bytes);
            if truncated || bytes.len() > 256 {
                message.push_str(" [error response may be truncated]");
            }
            return Err(ScmError::Http {
                op,
                status: status.as_u16(),
                message,
            });
        }
        if truncated {
            return Err(ScmError::read_only(format!(
                "GitHub response for {op} exceeded the size limit and was truncated"
            )));
        }
        serde_json::from_slice(&bytes).map_err(|_| ScmError::InvalidResponse { op })
    }

    async fn readonly_log(&self, repo: &str, id: u64) -> Result<(String, bool), ScmError> {
        let path = format!("/repos/{repo}/actions/jobs/{id}/logs");
        let (mut status, headers, mut bytes, mut truncated) = self
            .readonly_response(self.readonly_request(&path), "job_log", 512 * 1024)
            .await?;
        if status.is_redirection() {
            let location = headers
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or(ScmError::InvalidResponse {
                    op: "job_log_redirect",
                })?;
            let url = reqwest::Url::parse(location).map_err(|_| ScmError::InvalidResponse {
                op: "job_log_redirect",
            })?;
            if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
                return Err(ScmError::read_only(
                    "GitHub job log redirect is not a safe HTTPS URL".into(),
                ));
            }
            (status, _, bytes, truncated) = self
                .readonly_response(
                    self.http
                        .get(url)
                        .timeout(std::time::Duration::from_secs(20)),
                    "job_log_download",
                    512 * 1024,
                )
                .await?;
        }
        if !status.is_success() {
            let mut message = self.sanitize_error_body(&bytes);
            if truncated || bytes.len() > 256 {
                message.push_str(" [error response may be truncated]");
            }
            return Err(ScmError::Http {
                op: "job_log",
                status: status.as_u16(),
                message,
            });
        }
        let text = String::from_utf8_lossy(&bytes);
        let matches: Vec<_> = text
            .lines()
            .filter(|line| {
                let s = line.to_ascii_lowercase();
                s.contains("error") || s.contains("panicked") || s.contains("failed")
            })
            .collect();
        let lines = matches
            .iter()
            .rev()
            .take(20)
            .rev()
            .map(|s| &s[..s.floor_char_boundary(s.len().min(500))])
            .collect::<Vec<_>>()
            .join("\n");
        Ok((
            self.redact_tokens(&lines),
            truncated || matches.len() > 20 || matches.iter().any(|s| s.len() > 500),
        ))
    }
    pub fn new(config: GitHubConfig) -> Result<Self, ScmError> {
        if config.bot_token.expose().trim().is_empty() {
            return Err(ScmError::EmptyToken("bot"));
        }
        if config
            .reviewer_token
            .as_ref()
            .is_some_and(|t| t.expose().trim().is_empty())
        {
            return Err(ScmError::EmptyToken("reviewer"));
        }
        // Both authenticated clients must address the same configured
        // service. Plain HTTP is limited to the local fixture transport.
        let endpoint = |raw: &str| {
            let invalid = ScmError::InvalidResponse {
                op: "github_endpoint",
            };
            let url = reqwest::Url::parse(raw).map_err(|_| ScmError::InvalidResponse {
                op: "github_endpoint",
            })?;
            if raw.chars().any(char::is_control)
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || !(url.scheme() == "https"
                    || (url.scheme() == "http"
                        && matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))))
            {
                return Err(invalid);
            }
            Ok(url.origin())
        };
        if endpoint(&config.rest_base_url)? != endpoint(&config.graphql_url)? {
            return Err(ScmError::InvalidResponse {
                op: "github_endpoint",
            });
        }
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("polyclave-hub/0.5")
            .build()
            .map_err(|_| ScmError::Transport { op: "build_client" })?;
        Ok(Self { http, config })
    }

    async fn rest_json<T: for<'de> Deserialize<'de>>(
        &self,
        method: Method,
        path: &str,
        token: &SecretToken,
        body: Option<&impl Serialize>,
        op: &'static str,
    ) -> Result<T, ScmError> {
        let url = format!("{}{}", self.config.rest_base_url, path);
        let mut req = self
            .http
            .request(method, &url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .bearer_auth(token.expose());
        if let Some(payload) = body {
            req = req.json(payload);
        }
        let resp = req.send().await.map_err(|_| ScmError::Transport { op })?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|_| ScmError::Transport { op })?;
        if !status.is_success() {
            return Err(ScmError::Http {
                op,
                status: status.as_u16(),
                message: self.sanitize_error_body(&bytes),
            });
        }
        serde_json::from_slice(&bytes).map_err(|_| ScmError::InvalidResponse { op })
    }

    async fn rest_optional<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        token: &SecretToken,
        op: &'static str,
        forbidden_is_none: bool,
    ) -> Result<Option<T>, ScmError> {
        let url = format!("{}{}", self.config.rest_base_url, path);
        let resp = self
            .http
            .get(&url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .bearer_auth(token.expose())
            .send()
            .await
            .map_err(|_| ScmError::Transport { op })?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND || (forbidden_is_none && status == StatusCode::FORBIDDEN)
        {
            return Ok(None);
        }
        let bytes = resp.bytes().await.map_err(|_| ScmError::Transport { op })?;
        if !status.is_success() {
            return Err(ScmError::Http {
                op,
                status: status.as_u16(),
                message: self.sanitize_error_body(&bytes),
            });
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| ScmError::InvalidResponse { op })
    }

    async fn graphql<V: Serialize>(
        &self,
        query: &str,
        variables: V,
        op: &'static str,
    ) -> Result<serde_json::Value, ScmError> {
        let payload = serde_json::json!({
            "query": query,
            "variables": variables,
        });
        let resp = self
            .http
            .post(&self.config.graphql_url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .bearer_auth(self.config.bot_token.expose())
            .json(&payload)
            .send()
            .await
            .map_err(|_| ScmError::Transport { op })?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|_| ScmError::Transport { op })?;
        if !status.is_success() {
            return Err(ScmError::Http {
                op,
                status: status.as_u16(),
                message: self.sanitize_error_body(&bytes),
            });
        }
        let parsed: GraphQlEnvelope =
            serde_json::from_slice(&bytes).map_err(|_| ScmError::InvalidResponse { op })?;
        if let Some(errors) = parsed.errors {
            if !errors.is_empty() {
                let msg = errors
                    .into_iter()
                    .map(|e| e.message)
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(ScmError::GraphQl {
                    op,
                    message: self.redact_tokens(&msg),
                });
            }
        }
        Ok(parsed.data.unwrap_or(serde_json::Value::Null))
    }

    /// A successful envelope (even with no GraphQL errors) is not a receipt.
    /// Pin the response to the same PR node and reviewed revision as the input.
    async fn merge_pinned(
        &self,
        id: &str,
        head: &str,
        method: &str,
    ) -> Result<MergeReceipt, ScmError> {
        const OP: &str = "merge_pull_request";
        let invalid = || ScmError::InvalidResponse { op: OP };
        if id.trim().is_empty() || head.trim().is_empty() {
            return Err(invalid());
        }
        let data = self.graphql(
            r#"mutation MergePullRequest($pullRequestId: ID!, $expectedHeadOid: GitObjectID!, $mergeMethod: PullRequestMergeMethod!) {
                mergePullRequest(input: {
                    pullRequestId: $pullRequestId,
                    expectedHeadOid: $expectedHeadOid,
                    mergeMethod: $mergeMethod
                }) {
                    pullRequest {
                        id number headRefOid merged baseRefName
                        repository { nameWithOwner }
                        mergeCommit { oid }
                    }
                }
            }"#,
            serde_json::json!({"pullRequestId": id, "expectedHeadOid": head, "mergeMethod": method}),
            OP,
        ).await?;
        let pr = &data["mergePullRequest"]["pullRequest"];
        if pr["id"].as_str() != Some(id) || pr["headRefOid"].as_str() != Some(head) {
            return Err(invalid());
        }
        match pr["merged"].as_bool() {
            Some(true) => Ok(MergeReceipt {
                number: pr["number"].as_u64().ok_or_else(invalid)?,
                repo_slug: pr["repository"]["nameWithOwner"]
                    .as_str()
                    .ok_or_else(invalid)?
                    .into(),
                base_branch: pr["baseRefName"].as_str().ok_or_else(invalid)?.into(),
                merged_sha: pr["mergeCommit"]["oid"]
                    .as_str()
                    .filter(|s| crate::pr_gate::is_full_oid(s))
                    .ok_or_else(invalid)?
                    .into(),
            }),
            Some(false) => Err(ScmError::GraphQl {
                op: OP,
                message: "GitHub reported that the requested PR was not merged".into(),
            }),
            None => Err(invalid()),
        }
    }

    fn sanitize_error_body(&self, bytes: &[u8]) -> String {
        let raw = serde_json::from_slice::<GitHubApiError>(bytes)
            .map(|e| e.message)
            .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned());
        let trimmed = raw.trim();
        let bounded = &trimmed[..trimmed.floor_char_boundary(trimmed.len().min(256))];
        self.redact_tokens(bounded)
    }

    fn redact_tokens(&self, input: &str) -> String {
        let mut out = input.to_owned();
        for tok in [
            self.config.bot_token.expose(),
            self.config
                .reviewer_token
                .as_ref()
                .map(SecretToken::expose)
                .unwrap_or(""),
        ] {
            if !tok.is_empty() {
                out = out.replace(tok, "[REDACTED]");
            }
        }
        out
    }
}

impl ScmClient for GitHubScmClient {
    fn candidate_ci<'a>(
        &'a self,
        repo: &'a str,
        base: &'a str,
        head: &'a str,
    ) -> BoxFuture<'a, Result<CandidateCi, ScmError>> {
        Box::pin(async move {
            parse_repo_slug(repo)?;
            validate_head(head)?;
            let required = self.required_ci(repo, base).await?;
            let (checks, complete) = self.read_commit_checks(repo, head).await?;
            if !complete
                || checks.iter().any(|check| {
                    matches!(
                        check.source,
                        CheckSource::Run {
                            app_id: None | Some(0)
                        }
                    )
                })
            {
                return Err(ScmError::InvalidResponse { op: "candidate_ci" });
            }
            Ok(CandidateCi { checks, required })
        })
    }

    fn candidate_ci_evidence<'a>(
        &'a self,
        req: &'a CandidateCiRequest,
    ) -> BoxFuture<'a, Result<CandidateCiEvidence, ScmError>> {
        Box::pin(self.read_candidate_ci_evidence(req))
    }

    fn read_branch_data<'a>(
        &'a self,
        repo: &'a str,
        tool: &'a str,
        args: &'a serde_json::Value,
    ) -> BoxFuture<'a, Result<serde_json::Value, ScmError>> {
        Box::pin(async move {
            use serde_json::json;
            parse_repo_slug(repo)?;
            let get = |key: &str| {
                args.get(key)
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| ScmError::read_only(format!("{key} is required")))
            };
            let branch = || -> Result<&str, ScmError> {
                let b = get("branch")?;
                if !valid_branch_name(b) || b.len() > 200 {
                    return Err(ScmError::InvalidBranchName);
                }
                Ok(b)
            };
            let value = match tool {
                "list_branches" => {
                    let prefix = args.get("prefix").and_then(|v| v.as_str()).unwrap_or("");
                    if prefix.len() > 200 {
                        return Err(ScmError::read_only("branch prefix is too long".into()));
                    }
                    let data = self
                        .readonly_json(
                            &format!("/repos/{repo}/branches?per_page=100"),
                            "list_branches",
                        )
                        .await?;
                    let all = data.as_array().ok_or(ScmError::InvalidResponse {
                        op: "list_branches",
                    })?;
                    let branches: Vec<_> = all.iter().filter(|v| v["name"].as_str().is_some_and(|s| s.starts_with(prefix))).map(|v| json!({"name": bounded(&v["name"], 200), "sha": bounded(&v["commit"]["sha"], 80)})).collect();
                    json!({"branches":branches,"truncated":all.len() >= 100 || all.iter().any(|v| v["name"].as_str().is_some_and(|s| s.len()>200) || v["commit"]["sha"].as_str().is_some_and(|s| s.len()>80))})
                }
                "branch_commits" => {
                    let branch = branch()?;
                    let default;
                    let base = if let Some(base) = args.get("base").and_then(|v| v.as_str()) {
                        base
                    } else {
                        default = self
                            .readonly_json(&format!("/repos/{repo}"), "repository")
                            .await?;
                        default["default_branch"]
                            .as_str()
                            .ok_or(ScmError::InvalidResponse { op: "repository" })?
                    };
                    if !valid_branch_name(base) || base.len() > 200 {
                        return Err(ScmError::InvalidBranchName);
                    }
                    let data = self
                        .readonly_json(
                            &format!(
                                "/repos/{repo}/compare/{}...{}?per_page=100",
                                encode_component(base),
                                encode_component(branch)
                            ),
                            "branch_commits",
                        )
                        .await?;
                    let commits = data["commits"]
                        .as_array()
                        .ok_or(ScmError::InvalidResponse {
                            op: "branch_commits",
                        })?;
                    let files = data["files"].as_array().ok_or(ScmError::InvalidResponse {
                        op: "branch_commits",
                    })?;
                    let result: Vec<_> = commits.iter().take(100).map(|v| json!({"sha":bounded(&v["sha"],80),"subject":v["commit"]["message"].as_str().unwrap_or("").lines().next().map(|s| truncate_string(s,400)),"author":bounded(&v["commit"]["author"]["name"],200)})).collect();
                    let changed: Vec<_> = files.iter().take(100).map(|v| json!({"path":bounded(&v["filename"],400),"additions":v["additions"],"deletions":v["deletions"]})).collect();
                    let clipped = commits.iter().any(|v| {
                        v["sha"].as_str().is_some_and(|s| s.len() > 80)
                            || v["commit"]["message"]
                                .as_str()
                                .is_some_and(|s| s.lines().next().is_some_and(|s| s.len() > 400))
                            || v["commit"]["author"]["name"]
                                .as_str()
                                .is_some_and(|s| s.len() > 200)
                    }) || files
                        .iter()
                        .any(|v| v["filename"].as_str().is_some_and(|s| s.len() > 400));
                    json!({"base":base,"branch":branch,"commits":result,"files":changed,"truncated":clipped || commits.len() >= 100 || files.len() > 100 || data["total_commits"].as_u64().unwrap_or(0) > commits.len() as u64})
                }
                "read_branch_file" => {
                    let branch = branch()?;
                    let path = get("path")?;
                    if !crate::repo_tools::safe_repository_path(path)
                        || path.chars().any(char::is_control)
                    {
                        return Err(ScmError::read_only(
                            "path is outside the allowed repository files".into(),
                        ));
                    }
                    let parts: Vec<_> = path.split('/').collect();
                    if parts.len() > 32 {
                        return Err(ScmError::read_only("file path is too deep".into()));
                    }
                    let head = self
                        .readonly_json(
                            &format!("/repos/{repo}/branches/{}", encode_component(branch)),
                            "branch_head",
                        )
                        .await?;
                    let sha = head["commit"]["sha"]
                        .as_str()
                        .filter(|s| {
                            !s.is_empty()
                                && s.len() <= 64
                                && s.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                        .ok_or(ScmError::InvalidResponse { op: "branch_head" })?;
                    let mut tree = head["commit"]["commit"]["tree"]["sha"]
                        .as_str()
                        .filter(|s| {
                            !s.is_empty()
                                && s.len() <= 64
                                && s.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                        .ok_or(ScmError::InvalidResponse { op: "branch_tree" })?
                        .to_owned();
                    for (index, part) in parts.iter().enumerate() {
                        let data = self
                            .readonly_json(&format!("/repos/{repo}/git/trees/{tree}"), "file_tree")
                            .await?;
                        if data["truncated"].as_bool() != Some(false) {
                            return Err(ScmError::read_only(
                                "GitHub tree was truncated or incomplete".into(),
                            ));
                        }
                        let entries = data["tree"]
                            .as_array()
                            .ok_or(ScmError::InvalidResponse { op: "file_tree" })?;
                        let entry = entries
                            .iter()
                            .find(|entry| entry["path"].as_str() == Some(*part))
                            .ok_or(ScmError::Http {
                                op: "file_tree",
                                status: 404,
                                message: "file path not found".into(),
                            })?;
                        let last = index + 1 == parts.len();
                        if (last
                            && (!matches!(entry["mode"].as_str(), Some("100644" | "100755"))
                                || entry["type"] != "blob"))
                            || (!last && (entry["mode"] != "040000" || entry["type"] != "tree"))
                        {
                            return Err(ScmError::read_only(
                                "file path contains a symlink, submodule, or non-file".into(),
                            ));
                        }
                        tree = entry["sha"]
                            .as_str()
                            .filter(|s| {
                                !s.is_empty()
                                    && s.len() <= 64
                                    && s.bytes().all(|b| b.is_ascii_hexdigit())
                            })
                            .ok_or(ScmError::InvalidResponse { op: "file_tree" })?
                            .to_owned();
                    }
                    let data = self
                        .readonly_json(
                            &format!(
                                "/repos/{repo}/contents/{}?ref={}",
                                encode_branch_path(path),
                                encode_component(sha)
                            ),
                            "read_branch_file",
                        )
                        .await?;
                    if data["type"] != "file" || data["encoding"] != "base64" {
                        return Err(ScmError::read_only(
                            "GitHub path is not a supported text file".into(),
                        ));
                    }
                    if data["size"].as_u64().is_none_or(|n| n > 256 * 1024) {
                        return Err(ScmError::read_only(
                            "file exceeds the 256 KiB size limit".into(),
                        ));
                    }
                    let bytes = decode_base64(data["content"].as_str().ok_or(
                        ScmError::InvalidResponse {
                            op: "read_branch_file",
                        },
                    )?)?;
                    if data["size"].as_u64() != Some(bytes.len() as u64) {
                        return Err(ScmError::read_only(
                            "GitHub returned incomplete file content".into(),
                        ));
                    }
                    if bytes.len() > 256 * 1024
                        || bytes
                            .iter()
                            .any(|b| *b < 32 && !matches!(b, b'\n' | b'\r' | b'\t'))
                    {
                        return Err(ScmError::read_only(
                            "file is binary or exceeds the size limit".into(),
                        ));
                    }
                    let text = String::from_utf8(bytes)
                        .map_err(|_| ScmError::read_only("file is binary or not UTF-8".into()))?;
                    if text.contains("PRIVATE KEY-----") {
                        return Err(ScmError::read_only(
                            "file contains private key material".into(),
                        ));
                    }
                    json!({"path":path,"branch":branch,"content":text,"truncated":false})
                }
                "branch_ci_runs" => {
                    let branch = branch()?;
                    let head = self
                        .readonly_json(
                            &format!("/repos/{repo}/branches/{}", encode_component(branch)),
                            "branch_head",
                        )
                        .await?;
                    let sha = head["commit"]["sha"]
                        .as_str()
                        .filter(|s| {
                            !s.is_empty()
                                && s.len() <= 64
                                && s.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                        .ok_or(ScmError::InvalidResponse { op: "branch_head" })?;
                    let data = self
                        .readonly_json(
                            &format!("/repos/{repo}/actions/runs?head_sha={sha}&per_page=10"),
                            "branch_ci_runs",
                        )
                        .await?;
                    let runs =
                        data["workflow_runs"]
                            .as_array()
                            .ok_or(ScmError::InvalidResponse {
                                op: "branch_ci_runs",
                            })?;
                    let mut output = Vec::new();
                    let mut truncated = data["total_count"].as_u64().unwrap_or(runs.len() as u64)
                        > 5
                        || runs.len() > 5;
                    for run in runs.iter().take(5) {
                        let id = run["id"].as_u64().ok_or(ScmError::InvalidResponse {
                            op: "branch_ci_runs",
                        })?;
                        let data = self
                            .readonly_json(
                                &format!("/repos/{repo}/actions/runs/{id}/jobs?per_page=100"),
                                "branch_jobs",
                            )
                            .await?;
                        let jobs = data["jobs"]
                            .as_array()
                            .ok_or(ScmError::InvalidResponse { op: "branch_jobs" })?;
                        truncated |= data["total_count"].as_u64().unwrap_or(jobs.len() as u64) > 10
                            || jobs.len() > 10;
                        let mut result = Vec::new();
                        for job in jobs.iter().take(10) {
                            let id = job["id"]
                                .as_u64()
                                .ok_or(ScmError::InvalidResponse { op: "branch_jobs" })?;
                            let (excerpt, log_truncated) = if matches!(
                                job["conclusion"].as_str(),
                                Some(
                                    "failure" | "timed_out" | "startup_failure" | "action_required"
                                )
                            ) {
                                let (text, cut) = self.readonly_log(repo, id).await?;
                                (Some(text), cut)
                            } else {
                                (None, false)
                            };
                            truncated |= job["name"].as_str().is_some_and(|s| s.len() > 200)
                                || job["conclusion"].as_str().is_some_and(|s| s.len() > 100);
                            result.push(json!({"name":bounded(&job["name"],200),"conclusion":job["conclusion"].as_str().map(|s| truncate_string(s,100)),"duration_seconds":duration_seconds(job["started_at"].as_str(),job["completed_at"].as_str()),"log_excerpt":excerpt,"log_truncated":log_truncated}));
                        }
                        output.push(json!({"id":id,"jobs":result}));
                    }
                    json!({"head_sha":sha,"runs":output,"truncated":truncated})
                }
                _ => return Err(ScmError::read_only("unknown GitHub read-only tool".into())),
            };
            let mut result = value;
            redact_value(&mut result, self);
            Ok(result)
        })
    }
    fn apply_branch_protection<'a>(
        &'a self,
        repo: &'a str,
        base: &'a str,
    ) -> BoxFuture<'a, Result<ProtectionOutcome, ScmError>> {
        Box::pin(async move {
            parse_repo_slug(repo)?;
            if !valid_branch_name(base) {
                return Err(ScmError::InvalidBranchName);
            }
            let path = format!(
                "/repos/{repo}/branches/{}/protection",
                encode_component(base)
            );
            let result = async {
                let existing: Option<GitHubBranchProtection> = self.rest_optional(&path, &self.config.bot_token, "get_branch_protection", false).await?;
                let (method, path, body) = if let Some(protection) = existing {
                    let reviews = protection.required_pull_request_reviews.ok_or(ScmError::ProtectionWithoutReviews)?;
                    let mut body = serde_json::json!({"required_approving_review_count": reviews.required_approving_review_count.max(1)});
                    for (key, value) in reviews.other {
                        if matches!(key.as_str(), "dismiss_stale_reviews" | "require_code_owner_reviews" | "require_last_push_approval") { body[key] = value; }
                    }
                    (Method::PATCH, format!("{path}/required_pull_request_reviews"), body)
                } else {
                    (Method::PUT, path, serde_json::json!({"required_status_checks": null, "enforce_admins": false, "required_pull_request_reviews": {"required_approving_review_count": 1}, "restrictions": null}))
                };
                let response: serde_json::Value = self.rest_json(method, &path, &self.config.bot_token, Some(&body), "apply_branch_protection").await?;
                let count = response.get("required_approving_review_count").or_else(|| response.pointer("/required_pull_request_reviews/required_approving_review_count")).and_then(|v| v.as_u64()).and_then(|n| u32::try_from(n).ok()).ok_or(ScmError::InvalidResponse { op: "apply_branch_protection" })?;
                Ok(ProtectionOutcome { required_approving_review_count: count })
            }.await;
            result.map_err(|err| match err {
                ScmError::Http {
                    status: 403,
                    message,
                    ..
                } => {
                    let message = message.to_ascii_lowercase();
                    ScmError::ProtectionForbidden {
                        plan: message.contains("upgrade"),
                    }
                }
                other => other,
            })
        })
    }
    fn preflight_designated_merger<'a>(
        &'a self,
        repo: &'a str,
        base: &'a str,
        login: &'a str,
    ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
        Box::pin(async move {
            parse_repo_slug(repo)?;
            if !valid_branch_name(base) {
                return Err(ScmError::InvalidBranchName);
            }
            validate_login(login)?;
            let bot: GitHubUser = self
                .rest_json(
                    Method::GET,
                    "/user",
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "get_bot_user",
                )
                .await?;
            let info: GitHubRepo = self
                .rest_json(
                    Method::GET,
                    &format!("/repos/{repo}"),
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "get_repo",
                )
                .await?;
            let permission: Option<serde_json::Value> = self
                .rest_optional(
                    &format!("/repos/{repo}/collaborators/{login}/permission"),
                    &self.config.bot_token,
                    "get_merger_permission",
                    true,
                )
                .await?;
            let mut issues = Vec::new();
            if info.archived.unwrap_or(false) {
                issues.push("repository is archived".to_owned());
            }
            if !info
                .permissions
                .as_ref()
                .and_then(|p| p.push)
                .unwrap_or(false)
            {
                issues.push("token cannot push to repository".to_owned());
            }
            if bot.login.eq_ignore_ascii_case(login) {
                issues.push("the designated merger must be a different account".to_owned());
            }
            if !permission
                .as_ref()
                .and_then(|v| v.get("permission"))
                .and_then(|v| v.as_str())
                .is_some_and(|p| matches!(p, "admin" | "maintain" | "write"))
            {
                issues.push(format!("{login} cannot merge into {repo}"));
            }
            Ok(PreflightReport {
                bot_login: bot.login,
                reviewer_login: login.to_owned(),
                default_branch: info.default_branch,
                branch_protected: false,
                approval_required: false,
                required_approving_review_count: 0,
                squash_merge_allowed: info.allow_squash_merge.unwrap_or(false),
                merge_commit_allowed: info.allow_merge_commit.unwrap_or(false),
                rebase_merge_allowed: info.allow_rebase_merge.unwrap_or(false),
                auto_merge_allowed: info.allow_auto_merge.unwrap_or(false),
                passed: issues.is_empty(),
                issues,
            })
        })
    }

    fn request_reviewers<'a>(
        &'a self,
        repo: &'a str,
        number: u64,
        logins: &'a [String],
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async move {
            parse_repo_slug(repo)?;
            for login in logins {
                validate_login(login)?;
            }
            let _: serde_json::Value = self
                .rest_json(
                    Method::POST,
                    &format!("/repos/{repo}/pulls/{number}/requested_reviewers"),
                    &self.config.bot_token,
                    Some(&serde_json::json!({"reviewers": logins})),
                    "request_reviewers",
                )
                .await?;
            Ok(())
        })
    }

    fn comment_on_pr<'a>(
        &'a self,
        repo: &'a str,
        number: u64,
        body: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async move {
            parse_repo_slug(repo)?;
            if !publication::valid_report(body) || self.redact_tokens(body) != body {
                return Err(publication::refused());
            }
            let _: serde_json::Value = self
                .rest_json(
                    Method::POST,
                    &format!("/repos/{repo}/issues/{number}/comments"),
                    &self.config.bot_token,
                    Some(&serde_json::json!({"body": body})),
                    "comment_on_pr",
                )
                .await?;
            Ok(())
        })
    }

    fn has_reviewer_token(&self) -> bool {
        self.config.reviewer_token.is_some()
    }

    fn preflight_repo<'a>(
        &'a self,
        repo_slug: &'a str,
        base_branch: &'a str,
        policy: ScmPolicy,
    ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
        Box::pin(async move {
            let (owner, repo) = parse_repo_slug(repo_slug)?;
            if !valid_branch_name(base_branch) {
                return Err(ScmError::InvalidBranchName);
            }

            if policy == ScmPolicy::SingleAccount {
                let bot: GitHubUser = self
                    .rest_json(
                        Method::GET,
                        "/user",
                        &self.config.bot_token,
                        Option::<&()>::None,
                        "get_bot_user",
                    )
                    .await?;
                let repo: GitHubRepo = self
                    .rest_json(
                        Method::GET,
                        &format!("/repos/{owner}/{repo}"),
                        &self.config.bot_token,
                        Option::<&()>::None,
                        "get_repo",
                    )
                    .await?;
                let mut issues = Vec::new();
                if repo.archived.unwrap_or(false) {
                    issues.push("repository is archived".to_owned());
                }
                if !repo
                    .permissions
                    .as_ref()
                    .and_then(|p| p.push)
                    .unwrap_or(false)
                {
                    issues.push("token cannot push to repository".to_owned());
                }
                let protection: Option<GitHubBranchProtection> = self
                    .rest_optional(
                        &format!(
                            "/repos/{repo_slug}/branches/{}/protection",
                            encode_component(base_branch)
                        ),
                        &self.config.bot_token,
                        "get_branch_protection",
                        true,
                    )
                    .await?;
                let rules: Option<Vec<GitHubBranchRule>> = self
                    .rest_optional(
                        &format!(
                            "/repos/{repo_slug}/rules/branches/{}",
                            encode_component(base_branch)
                        ),
                        &self.config.bot_token,
                        "get_branch_rules",
                        true,
                    )
                    .await?;
                let classic_count = protection
                    .as_ref()
                    .and_then(|p| p.required_pull_request_reviews.as_ref())
                    .map(|r| r.required_approving_review_count)
                    .unwrap_or(0);
                let rules_count = rules
                    .as_ref()
                    .into_iter()
                    .flatten()
                    .filter(|r| r.rule_type == "pull_request")
                    .filter_map(|r| r.parameters.as_ref())
                    .map(|p| p.required_approving_review_count)
                    .max()
                    .unwrap_or(0);
                let required_approving_review_count = classic_count.max(rules_count);
                let approval_required = required_approving_review_count > 0;
                let branch_protected =
                    protection.is_some() || rules.as_ref().is_some_and(|r| !r.is_empty());
                if approval_required {
                    issues.push(format!("branch '{base_branch}' requires an approving review; single-account cannot provide one. Turn on protected-branch mode for {repo_slug} with a second account or a designated merger."));
                }
                return Ok(PreflightReport {
                    bot_login: bot.login,
                    reviewer_login: String::new(),
                    default_branch: repo.default_branch,
                    branch_protected,
                    approval_required,
                    required_approving_review_count,
                    squash_merge_allowed: repo.allow_squash_merge.unwrap_or(false),
                    merge_commit_allowed: repo.allow_merge_commit.unwrap_or(false),
                    rebase_merge_allowed: repo.allow_rebase_merge.unwrap_or(false),
                    auto_merge_allowed: repo.allow_auto_merge.unwrap_or(false),
                    passed: issues.is_empty(),
                    issues,
                });
            }

            let Some(reviewer_token) = self.config.reviewer_token.as_ref() else {
                return Ok(PreflightReport {
                    bot_login: String::new(),
                    reviewer_login: String::new(),
                    default_branch: String::new(),
                    branch_protected: false,
                    approval_required: false,
                    required_approving_review_count: 0,
                    squash_merge_allowed: false,
                    merge_commit_allowed: false,
                    rebase_merge_allowed: false,
                    auto_merge_allowed: false,
                    passed: false,
                    issues: vec!["strict policy needs a separate reviewer account token".to_owned()],
                });
            };
            let bot_user: GitHubUser = self
                .rest_json(
                    Method::GET,
                    "/user",
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "get_bot_user",
                )
                .await?;
            let reviewer_user: GitHubUser = self
                .rest_json(
                    Method::GET,
                    "/user",
                    reviewer_token,
                    Option::<&()>::None,
                    "get_reviewer_user",
                )
                .await?;

            if bot_user.login.eq_ignore_ascii_case(&reviewer_user.login) {
                return Err(ScmError::SameBotAndReviewerAccount {
                    login: bot_user.login,
                });
            }

            let repo_path = format!("/repos/{owner}/{repo}");
            let repo_info: GitHubRepo = self
                .rest_json(
                    Method::GET,
                    &repo_path,
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "get_repo",
                )
                .await?;

            let prot_path = format!(
                "/repos/{owner}/{repo}/branches/{}/protection",
                encode_component(base_branch)
            );
            let protection: Option<GitHubBranchProtection> = self
                .rest_optional(
                    &prot_path,
                    &self.config.bot_token,
                    "get_branch_protection",
                    false,
                )
                .await?;

            let branch_protected = protection.is_some();
            let required_approving_review_count = protection
                .as_ref()
                .and_then(|p| p.required_pull_request_reviews.as_ref())
                .map(|r| r.required_approving_review_count)
                .unwrap_or(0);
            let approval_required = required_approving_review_count >= 1;
            let squash_merge_allowed = repo_info.allow_squash_merge.unwrap_or(false);
            let auto_merge_allowed = repo_info.allow_auto_merge.unwrap_or(false);

            let mut issues = Vec::new();
            if !branch_protected {
                issues.push(format!("branch '{base_branch}' has no protection rules"));
            }
            if !approval_required {
                issues.push(format!(
                    "branch '{base_branch}' does not require at least 1 approving review"
                ));
            }
            if !squash_merge_allowed {
                issues.push("repository does not allow squash merges".to_owned());
            }
            if !auto_merge_allowed {
                issues.push("repository does not have auto-merge enabled".to_owned());
            }

            Ok(PreflightReport {
                bot_login: bot_user.login,
                reviewer_login: reviewer_user.login,
                default_branch: repo_info.default_branch,
                branch_protected,
                approval_required,
                required_approving_review_count,
                squash_merge_allowed,
                merge_commit_allowed: repo_info.allow_merge_commit.unwrap_or(false),
                rebase_merge_allowed: repo_info.allow_rebase_merge.unwrap_or(false),
                auto_merge_allowed,
                passed: issues.is_empty(),
                issues,
            })
        })
    }

    fn open_or_find_pr<'a>(
        &'a self,
        req: OpenPrRequest,
    ) -> BoxFuture<'a, Result<PullRequestInfo, ScmError>> {
        Box::pin(async move {
            let (owner, repo) = parse_repo_slug(&req.repo_slug)?;
            if !publication::valid_draft(&req.title, &req.body)
                || self.redact_tokens(&req.title) != req.title
                || self.redact_tokens(&req.body) != req.body
            {
                return Err(publication::refused());
            }
            if !valid_branch_name(&req.head_branch) || !valid_branch_name(&req.base_branch) {
                return Err(ScmError::InvalidBranchName);
            }
            // Give the query builder raw names exactly once; the JSON payload
            // below also requires the original (not URL-encoded) names.
            let mut url = reqwest::Url::parse(&self.config.rest_base_url)
                .map_err(|_| ScmError::InvalidResponse { op: "find_pr" })?;
            url.query_pairs_mut()
                .append_pair("state", "open")
                .append_pair("head", &format!("{owner}:{}", req.head_branch))
                .append_pair("base", &req.base_branch);
            let query = url
                .query()
                .ok_or(ScmError::InvalidResponse { op: "find_pr" })?;
            let find_path = format!("/repos/{owner}/{repo}/pulls?{query}");
            let existing: Vec<GitHubPull> = self
                .rest_json(
                    Method::GET,
                    &find_path,
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "find_pr",
                )
                .await?;
            if let Some(pr) = existing.into_iter().next() {
                return Ok(PullRequestInfo {
                    number: pr.number,
                    node_id: pr.node_id,
                    head_sha: pr.head.sha,
                    state: pr.state,
                    html_url: pr.html_url,
                    created: false,
                });
            }

            let create_path = format!("/repos/{owner}/{repo}/pulls");
            let payload = CreatePullPayload {
                title: &req.title,
                head: &req.head_branch,
                base: &req.base_branch,
                body: &req.body,
            };
            let pr: GitHubPull = self
                .rest_json(
                    Method::POST,
                    &create_path,
                    &self.config.bot_token,
                    Some(&payload),
                    "create_pr",
                )
                .await?;
            Ok(PullRequestInfo {
                number: pr.number,
                node_id: pr.node_id,
                head_sha: pr.head.sha,
                state: pr.state,
                html_url: pr.html_url,
                created: true,
            })
        })
    }

    fn submit_review<'a>(
        &'a self,
        req: SubmitReviewRequest,
    ) -> BoxFuture<'a, Result<SubmittedReview, ScmError>> {
        Box::pin(async move {
            let (owner, repo) = parse_repo_slug(&req.repo_slug)?;
            let formatted_body = publication::review_body(&req).ok_or_else(publication::refused)?;
            if self.redact_tokens(&formatted_body) != formatted_body {
                return Err(publication::refused());
            }

            let path = format!("/repos/{owner}/{repo}/pulls/{}/reviews", req.pr_number);
            let payload = CreateReviewPayload {
                commit_id: &req.reviewed_sha,
                body: &formatted_body,
                event: req.event.as_github_str(),
            };
            let created: GitHubReviewResponse = self
                .rest_json(
                    Method::POST,
                    &path,
                    if matches!(
                        req.scm_policy,
                        ScmPolicy::SingleAccount | ScmPolicy::DesignatedMerger
                    ) {
                        &self.config.bot_token
                    } else {
                        self.config
                            .reviewer_token
                            .as_ref()
                            .ok_or(ScmError::EmptyToken("reviewer"))?
                    },
                    Some(&payload),
                    "submit_review",
                )
                .await?;

            Ok(SubmittedReview {
                id: created.id,
                commit_id: created.commit_id.unwrap_or(req.reviewed_sha),
                state: created.state,
                html_url: created.html_url.unwrap_or_default(),
            })
        })
    }

    fn enable_auto_merge<'a>(
        &'a self,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async move {
            const MUTATION: &str = r#"
                mutation EnableAutoMerge($pullRequestId: ID!, $expectedHeadOid: GitObjectID!, $mergeMethod: PullRequestMergeMethod!) {
                    enablePullRequestAutoMerge(input: {
                        pullRequestId: $pullRequestId,
                        expectedHeadOid: $expectedHeadOid,
                        mergeMethod: $mergeMethod
                    }) {
                        pullRequest {
                            id
                            autoMergeRequest { enabledAt }
                        }
                    }
                }
            "#;
            self.graphql(
                MUTATION,
                serde_json::json!({
                    "pullRequestId": pr_node_id,
                    "expectedHeadOid": expected_head_oid,
                    "mergeMethod": "SQUASH",
                }),
                "enable_auto_merge",
            )
            .await?;
            Ok(())
        })
    }

    fn disable_auto_merge<'a>(
        &'a self,
        pr_node_id: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async move {
            const MUTATION: &str = r#"
                mutation DisableAutoMerge($pullRequestId: ID!) {
                    disablePullRequestAutoMerge(input: {
                        pullRequestId: $pullRequestId
                    }) {
                        pullRequest {
                            id
                            merged
                            autoMergeRequest { enabledAt }
                        }
                    }
                }
            "#;
            let data = self
                .graphql(
                    MUTATION,
                    serde_json::json!({
                        "pullRequestId": pr_node_id,
                    }),
                    "disable_auto_merge",
                )
                .await?;
            let pr = &data["disablePullRequestAutoMerge"]["pullRequest"];
            // Indexing a missing field would silently turn it into JSON null.
            if pr_node_id.trim().is_empty()
                || pr["id"].as_str() != Some(pr_node_id)
                || pr
                    .get("merged")
                    .is_some_and(|value| value.as_bool() != Some(false))
                || !matches!(pr.get("autoMergeRequest"), Some(serde_json::Value::Null))
            {
                return Err(ScmError::InvalidResponse {
                    op: "disable_auto_merge",
                });
            }
            Ok(())
        })
    }

    fn merge_pull_request<'a>(
        &'a self,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<MergeReceipt, ScmError>> {
        Box::pin(self.merge_pinned(pr_node_id, expected_head_oid, "SQUASH"))
    }

    fn merge_single_account<'a>(
        &'a self,
        repo_slug: &'a str,
        pr_node_id: &'a str,
        expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<MergeReceipt, ScmError>> {
        Box::pin(async move {
            let (owner, repo) = parse_repo_slug(repo_slug)?;
            let info: GitHubRepo = self
                .rest_json(
                    Method::GET,
                    &format!("/repos/{owner}/{repo}"),
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "get_repo",
                )
                .await?;
            let method = if info.allow_squash_merge.unwrap_or(false) {
                "SQUASH"
            } else if info.allow_merge_commit.unwrap_or(false) {
                "MERGE"
            } else if info.allow_rebase_merge.unwrap_or(false) {
                "REBASE"
            } else {
                return Err(ScmError::Http {
                    op: "merge_pull_request",
                    status: 409,
                    message: "the repository allows no merge method; enable squash, merge or rebase merges".into(),
                });
            };
            self.merge_pinned(pr_node_id, expected_head_oid, method)
                .await
        })
    }

    fn get_pr_merge_state_status<'a>(
        &'a self,
        pr_node_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, ScmError>> {
        Box::pin(async move {
            const MERGE_STATE_QUERY: &str = r#"
                query PrMergeState($id: ID!) {
                    node(id: $id) {
                        ... on PullRequest {
                            mergeStateStatus
                        }
                    }
                }
            "#;
            let data = self
                .graphql(
                    MERGE_STATE_QUERY,
                    serde_json::json!({ "id": pr_node_id }),
                    "get_pr_merge_state_status",
                )
                .await?;
            Ok(data
                .get("node")
                .and_then(|node| node.get("mergeStateStatus"))
                .and_then(|v| v.as_str())
                .map(str::to_owned))
        })
    }

    fn get_pr_review_decision<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, ScmError>> {
        Box::pin(async move {
            let data = self.graphql("query PrReviewDecision($id: ID!) { node(id: $id) { ... on PullRequest { reviewDecision } } }", serde_json::json!({"id": id}), "get_pr_review_decision").await?;
            Ok(data
                .get("node")
                .and_then(|n| n.get("reviewDecision"))
                .and_then(|v| v.as_str())
                .map(str::to_owned))
        })
    }

    fn get_pr_state<'a>(
        &'a self,
        repo_slug: &'a str,
        pr_number: u64,
    ) -> BoxFuture<'a, Result<PrState, ScmError>> {
        Box::pin(async move {
            let (owner, repo) = parse_repo_slug(repo_slug)?;
            let path = format!("/repos/{owner}/{repo}/pulls/{pr_number}");
            let pr: GitHubPull = self
                .rest_json(
                    Method::GET,
                    &path,
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "get_pr_state",
                )
                .await?;
            let invalid = || ScmError::InvalidResponse { op: "get_pr_state" };
            if pr.number != pr_number || pr.node_id.trim().is_empty() {
                return Err(invalid());
            }
            let merged = pr.merged.ok_or_else(invalid)?;
            // A merged PR goes to merge verification even if GitHub omits
            // auto_merge. For a live PR an absent field is not a disarm.
            let auto_merge_enabled = match pr.auto_merge {
                Some(serde_json::Value::Object(request)) if !request.is_empty() => true,
                Some(serde_json::Value::Null) => false,
                _ if merged => false,
                _ => return Err(invalid()),
            };
            Ok(PrState {
                base: pr.base.and_then(|base| {
                    base.repo.map(|repo| PrBase {
                        repo_slug: repo.full_name,
                        branch: base.r#ref,
                        sha: base.sha,
                    })
                }),
                merge_commit_sha: pr.merge_commit_sha,
                number: pr.number,
                node_id: pr.node_id,
                state: pr.state,
                merged,
                merged_by: pr.merged_by.and_then(|user| user.login),
                mergeable: pr.mergeable,
                mergeable_state: pr.mergeable_state,
                merge_state_status: None,
                head_sha: pr.head.sha,
                auto_merge_enabled,
                html_url: pr.html_url,
            })
        })
    }

    fn list_pr_checks_and_comments<'a>(
        &'a self,
        repo_slug: &'a str,
        pr_number: u64,
        head_sha: &'a str,
    ) -> BoxFuture<'a, Result<PrChecksAndComments, ScmError>> {
        Box::pin(async move {
            let (owner, repo) = parse_repo_slug(repo_slug)?;
            validate_head(head_sha)?;
            let (check_runs, checks_complete) =
                self.read_commit_checks(repo_slug, head_sha).await?;
            let comments_path = format!("/repos/{owner}/{repo}/issues/{pr_number}/comments");
            let reviews_path = format!("/repos/{owner}/{repo}/pulls/{pr_number}/reviews");

            let comments_resp: Vec<GitHubIssueComment> = self
                .rest_json(
                    Method::GET,
                    &comments_path,
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "list_issue_comments",
                )
                .await?;
            let reviews_resp: Vec<GitHubReviewResponse> = self
                .rest_json(
                    Method::GET,
                    &reviews_path,
                    &self.config.bot_token,
                    Option::<&()>::None,
                    "list_pr_reviews",
                )
                .await?;

            Ok(PrChecksAndComments {
                checks_complete,
                check_runs,
                comments: comments_resp
                    .into_iter()
                    .map(|c| PrCommentInfo {
                        id: c.id,
                        author_login: c.user.map(|u| u.login).unwrap_or_default(),
                        body: c.body.unwrap_or_default(),
                        created_at: c.created_at,
                    })
                    .collect(),
                reviews: reviews_resp
                    .into_iter()
                    .map(|r| {
                        let body = r.body.unwrap_or_default();
                        let is_agent_reviewer = is_agent_reviewer_marker(&body);
                        PrReviewInfo {
                            id: r.id,
                            author_login: r.user.map(|u| u.login).unwrap_or_default(),
                            state: r.state,
                            commit_id: r.commit_id,
                            body,
                            submitted_at: r.submitted_at,
                            is_agent_reviewer,
                        }
                    })
                    .collect(),
            })
        })
    }
}

fn truncate_string(s: &str, limit: usize) -> String {
    s[..s.floor_char_boundary(s.len().min(limit))].to_owned()
}
fn bounded(v: &serde_json::Value, limit: usize) -> String {
    truncate_string(v.as_str().unwrap_or(""), limit)
}
fn redact_value(value: &mut serde_json::Value, client: &GitHubScmClient) {
    match value {
        serde_json::Value::String(s) => *s = client.redact_tokens(s),
        serde_json::Value::Array(items) => items.iter_mut().for_each(|v| redact_value(v, client)),
        serde_json::Value::Object(items) => {
            items.values_mut().for_each(|v| redact_value(v, client))
        }
        _ => {}
    }
}
// One path segment (even when a branch name contains slashes) or a
// scalar query value. Repository file paths keep their component separators.
fn encode_component(value: &str) -> String {
    encode_branch_path(value).replace('/', "%2F")
}

fn decode_base64(input: &str) -> Result<Vec<u8>, ScmError> {
    let mut result = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0u32;
    let mut padded = false;
    for c in input.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            padded = true;
            continue;
        }
        if padded {
            return Err(ScmError::InvalidResponse { op: "file_base64" });
        }
        let n = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(ScmError::InvalidResponse { op: "file_base64" }),
        };
        acc = (acc << 6) | u32::from(n);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            result.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if bits >= 6 || acc != 0 {
        return Err(ScmError::InvalidResponse { op: "file_base64" });
    }
    Ok(result)
}

fn timestamp_seconds(value: &str) -> Option<i64> {
    if value.len() != 20 || !value.is_ascii() || !value.ends_with('Z') {
        return None;
    }
    let n = |a, b| value.get(a..b)?.parse::<i64>().ok();
    let year = n(0, 4)?;
    let month = n(5, 7)?;
    let day = n(8, 10)?;
    let hour = n(11, 13)?;
    let minute = n(14, 16)?;
    let second = n(17, 19)?;
    if &value[4..5] != "-"
        || &value[7..8] != "-"
        || &value[10..11] != "T"
        || &value[13..14] != ":"
        || &value[16..17] != ":"
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let days =
        era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + day - 1 - 719468;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}
fn duration_seconds(start: Option<&str>, end: Option<&str>) -> Option<i64> {
    let seconds = timestamp_seconds(end?)? - timestamp_seconds(start?)?;
    (seconds >= 0).then_some(seconds)
}

/// Encode a path while retaining its component separators. Use
/// `encode_component` instead when a whole ref belongs to one path segment.
fn encode_branch_path(branch: &str) -> String {
    let mut out = String::with_capacity(branch.len());
    for b in branch.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn validate_head(sha: &str) -> Result<(), ScmError> {
    if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ScmError::InvalidResponse { op: "ci_sha" });
    }
    Ok(())
}

fn validate_login(login: &str) -> Result<(), ScmError> {
    if login.is_empty()
        || login.len() > 39
        || login.starts_with('-')
        || login.ends_with('-')
        || login.contains("--")
        || !login
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    {
        return Err(ScmError::read_only("invalid GitHub login".into()));
    }
    Ok(())
}

fn parse_repo_slug(slug: &str) -> Result<(&str, &str), ScmError> {
    let (owner, repo) = slug.split_once('/').unwrap_or_default();
    if validate_login(owner).is_err()
        || repo.is_empty()
        || repo == "."
        || repo.len() > 100
        || repo.contains("..")
        || !repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(ScmError::InvalidRepoSlug(slug.to_owned()));
    }
    Ok((owner, repo))
}

#[derive(Deserialize)]
struct GitHubApiError {
    message: String,
}

#[derive(Deserialize)]
struct GraphQlEnvelope {
    data: Option<serde_json::Value>,
    errors: Option<Vec<GraphQlErrorItem>>,
}

#[derive(Deserialize)]
struct GraphQlErrorItem {
    message: String,
}

#[derive(Deserialize)]
struct GitHubUser {
    login: String,
}

#[derive(Deserialize)]
struct GitHubRepo {
    default_branch: String,
    allow_squash_merge: Option<bool>,
    allow_auto_merge: Option<bool>,
    allow_merge_commit: Option<bool>,
    allow_rebase_merge: Option<bool>,
    archived: Option<bool>,
    permissions: Option<GitHubPermissions>,
}

#[derive(Deserialize)]
struct GitHubPermissions {
    push: Option<bool>,
}

#[derive(Deserialize)]
struct GitHubBranchProtection {
    required_pull_request_reviews: Option<GitHubRequiredReviews>,
}

#[derive(Deserialize)]
struct GitHubRequiredReviews {
    #[serde(flatten)]
    other: std::collections::HashMap<String, serde_json::Value>,
    #[serde(default)]
    required_approving_review_count: u32,
}

#[derive(Deserialize)]
struct GitHubBranchRule {
    #[serde(rename = "type")]
    rule_type: String,
    parameters: Option<GitHubRequiredReviews>,
}

#[derive(Serialize)]
struct CreatePullPayload<'a> {
    title: &'a str,
    head: &'a str,
    base: &'a str,
    body: &'a str,
}

#[derive(Deserialize)]
struct GitHubPullBase {
    r#ref: String,
    sha: String,
    repo: Option<GitHubPullRepo>,
}

#[derive(Deserialize)]
struct GitHubPullRepo {
    full_name: String,
}

#[derive(Deserialize)]
struct GitHubMergeActor {
    login: Option<String>,
}

#[derive(Deserialize)]
struct GitHubPull {
    base: Option<GitHubPullBase>,
    merge_commit_sha: Option<String>,
    number: u64,
    node_id: String,
    state: String,
    html_url: String,
    head: GitHubPullHead,
    merged: Option<bool>,
    merged_by: Option<GitHubMergeActor>,
    mergeable: Option<bool>,
    mergeable_state: Option<String>,
    #[serde(default, deserialize_with = "present_auto_merge")]
    auto_merge: Option<serde_json::Value>,
}

// The default (None) is for omission; an explicit null must survive serde.
fn present_auto_merge<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(de).map(Some)
}

#[derive(Deserialize)]
struct GitHubPullHead {
    sha: String,
}

#[derive(Serialize)]
struct CreateReviewPayload<'a> {
    commit_id: &'a str,
    body: &'a str,
    event: &'a str,
}

#[derive(Deserialize)]
struct GitHubReviewResponse {
    id: u64,
    state: String,
    commit_id: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    submitted_at: Option<String>,
    user: Option<GitHubUser>,
}

/// GitHub serves at most 100 checks per page; 50 pages (5,000 checks) is far
/// beyond any real pull request, and reaching it means the list is partial.
const MAX_CHECK_RUN_PAGES: u32 = 50;

#[derive(Deserialize)]
struct GitHubCheckRunsResponse {
    #[serde(default)]
    total_count: Option<u64>,
    check_runs: Vec<GitHubCheckRun>,
}

#[derive(Deserialize)]
struct GitHubApp {
    id: u64,
}

#[derive(Deserialize)]
struct GitHubCheckRun {
    head_sha: Option<String>,
    app: Option<GitHubApp>,
    id: u64,
    name: String,
    status: String,
    conclusion: Option<String>,
    html_url: Option<String>,
}

#[derive(Deserialize)]
struct GitHubIssueComment {
    id: u64,
    body: Option<String>,
    created_at: String,
    user: Option<GitHubUser>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::{Path as AxumPath, Query, State},
        http::{HeaderMap, StatusCode},
        routing::{get, post},
        Json, Router,
    };
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn readonly_tools_use_github_and_report_404() {
        use axum::{routing::get, Json, Router};
        async fn reply(uri: axum::http::Uri) -> (StatusCode, Json<serde_json::Value>) {
            let p = uri.path();
            if !p.starts_with("/repos/o/r") {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"message":"not found"})),
                );
            }
            let v = if p.ends_with("/branches") {
                serde_json::json!([{"name":"dot/test","commit":{"sha":"abc"}}])
            } else if p.ends_with("/branches/dot%2Ftest") {
                serde_json::json!({"commit":{"sha":"abc","commit":{"tree":{"sha":"def"}}}})
            } else if p.ends_with("/git/trees/def") {
                serde_json::json!({"truncated":false,"tree":[{"path":"f","mode":"100644","type":"blob","sha":"abc"},{"path":"binary","mode":"100644","type":"blob","sha":"abc"},{"path":"link","mode":"120000","type":"blob","sha":"abc"}]})
            } else if p.ends_with("/compare/main...dot%2Ftest") {
                serde_json::json!({"commits":[{"sha":"abc","commit":{"message":"subject\nbody","author":{"name":"A"}}}],"files":[{"filename":"f","additions":1,"deletions":2}]})
            } else if p.ends_with("/contents/f") {
                serde_json::json!({"type":"file","size":5,"encoding":"base64","content":"aGVsbG8="})
            } else if p.ends_with("/contents/binary") {
                serde_json::json!({"type":"file","size":1,"encoding":"base64","content":"AA=="})
            } else if p.ends_with("/actions/runs") {
                serde_json::json!({"total_count":1,"workflow_runs":[{"id":7,"head_sha":"abc"}]})
            } else if p.ends_with("/actions/runs/7/jobs") {
                serde_json::json!({"total_count":1,"jobs":[{"id":1,"name":"build","conclusion":"failure","started_at":"2026-12-01T00:00:00Z","completed_at":"2026-12-01T00:00:10Z"}]})
            } else if p.ends_with("/actions/jobs/1/logs") {
                serde_json::json!("FAILED secret")
            } else if p.ends_with("/repos/o/r") {
                serde_json::json!({"default_branch":"main"})
            } else {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"message":"not found"})),
                );
            };
            (StatusCode::OK, Json(v))
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().fallback(get(reply)))
                .await
                .unwrap()
        });
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("secret"), None).with_base_urls(&base, &base),
        )
        .unwrap();
        for (tool, args, expected) in [
            (
                "list_branches",
                serde_json::json!({"prefix":"dot/"}),
                "dot/test",
            ),
            (
                "branch_commits",
                serde_json::json!({"branch":"dot/test"}),
                "subject",
            ),
            (
                "read_branch_file",
                serde_json::json!({"branch":"dot/test","path":"f"}),
                "hello",
            ),
            (
                "branch_ci_runs",
                serde_json::json!({"branch":"dot/test"}),
                "failure",
            ),
        ] {
            let result = client
                .read_branch_data("o/r", tool, &args)
                .await
                .unwrap()
                .to_string();
            assert!(result.contains(expected), "{tool}: {result}");
            assert!(client
                .read_branch_data("missing/repo", tool, &args)
                .await
                .unwrap_err()
                .to_string()
                .contains("404"));
        }
        let ci = client
            .read_branch_data(
                "o/r",
                "branch_ci_runs",
                &serde_json::json!({"branch":"dot/test"}),
            )
            .await
            .unwrap();
        assert_eq!(ci["runs"][0]["jobs"][0]["duration_seconds"], 10);
        assert!(ci.to_string().contains("[REDACTED]"));
        assert!(client
            .read_branch_data(
                "o/r",
                "read_branch_file",
                &serde_json::json!({"branch":"dot/test","path":"binary"})
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("binary"));
        assert!(client
            .read_branch_data(
                "o/r",
                "read_branch_file",
                &serde_json::json!({"branch":"dot/test","path":"link"})
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("symlink"));
        assert!(client
            .read_branch_data(
                "o/r",
                "read_branch_file",
                &serde_json::json!({"branch":"dot/test","path":"../secret"})
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("outside"));
        server.abort();
    }

    #[test]
    fn readonly_decoding_and_duration_are_bounded() {
        assert_eq!(decode_base64("aGVs\nbG8=").unwrap(), b"hello");
        assert!(decode_base64("!!").is_err());
        assert_eq!(
            duration_seconds(Some("2026-12-01T00:00:00Z"), Some("2026-12-01T00:00:10Z")),
            Some(10)
        );
        assert_eq!(
            duration_seconds(Some("éééééééééé"), Some("2026-12-01T00:00:10Z")),
            None
        );
    }

    #[derive(Clone, Default)]
    struct MockGitHubState {
        bot_token: String,
        reviewer_token: String,
        same_user_mode: bool,
        allow_auto_merge: bool,
        allow_squash_merge: bool,
        branch_protected: bool,
        required_approvals: u32,
        rules_approvals: Option<u32>,
        protection_forbidden: bool,
        protection_error: Option<String>,
        protection_no_reviews: bool,
        protection_write_error: Option<String>,
        protection_writes: Vec<(String, serde_json::Value)>,
        rules_forbidden: bool,
        archived: bool,
        push: bool,
        merger_permission: Option<String>,
        allow_merge_commit: bool,
        allow_rebase_merge: bool,
        prs: Vec<serde_json::Value>,
        reviews: Vec<serde_json::Value>,
        auto_merge_calls: Vec<(String, serde_json::Value)>,
        fail_next_graphql: Option<String>,
    }

    fn bearer(headers: &HeaderMap) -> Option<String> {
        headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(str::to_owned)
    }

    async fn spawn_mock_github(state: Arc<Mutex<MockGitHubState>>) -> String {
        let app = Router::new()
            .route(
                "/user",
                get(
                    |State(st): State<Arc<Mutex<MockGitHubState>>>, headers: HeaderMap| async move {
                        let tok = bearer(&headers).unwrap_or_default();
                        let guard = st.lock().unwrap();
                        if tok == guard.bot_token {
                            (StatusCode::OK, Json(serde_json::json!({ "login": "polyclave-bot" })))
                        } else if tok == guard.reviewer_token {
                            let login = if guard.same_user_mode {
                                "PolyClave-Bot"
                            } else {
                                "polyclave-reviewer"
                            };
                            (StatusCode::OK, Json(serde_json::json!({ "login": login })))
                        } else {
                            (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "message": "Bad credentials" })))
                        }
                    },
                ),
            )
            .route(
                "/repos/{owner}/{repo}",
                get(|State(st): State<Arc<Mutex<MockGitHubState>>>| async move {
                    let guard = st.lock().unwrap();
                    Json(serde_json::json!({
                        "default_branch": "main",
                        "allow_squash_merge": guard.allow_squash_merge,
                        "allow_auto_merge": guard.allow_auto_merge,
                        "archived": guard.archived,
                        "permissions": {"push": guard.push},
                        "allow_merge_commit": guard.allow_merge_commit,
                        "allow_rebase_merge": guard.allow_rebase_merge,
                    }))
                }),
            )
            .route(
                "/repos/{owner}/{repo}/collaborators/{login}/permission",
                get(|State(st): State<Arc<Mutex<MockGitHubState>>>| async move {
                    match &st.lock().unwrap().merger_permission {
                        Some(permission) => (StatusCode::OK, Json(serde_json::json!({"permission": permission}))),
                        None => (StatusCode::NOT_FOUND, Json(serde_json::json!({}))),
                    }
                }),
            )
            .route(
                "/repos/{owner}/{repo}/branches/{branch}/protection",
                get(|State(st): State<Arc<Mutex<MockGitHubState>>>| async move {
                    let guard = st.lock().unwrap();
                    if let Some(message) = &guard.protection_error { return (StatusCode::FORBIDDEN, Json(serde_json::json!({"message": message}))); }
                    if guard.protection_forbidden {
                        return (StatusCode::FORBIDDEN, Json(serde_json::json!({"message": "private body"})));
                    }
                    if !guard.branch_protected {
                        return (
                            StatusCode::NOT_FOUND,
                            Json(serde_json::json!({ "message": "Branch not protected" })),
                        );
                    }
                    if guard.protection_no_reviews { return (StatusCode::OK, Json(serde_json::json!({}))); }
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "required_pull_request_reviews": {
                                "required_approving_review_count": guard.required_approvals,
                                "dismiss_stale_reviews": true,
                                "require_code_owner_reviews": false,
                                "require_last_push_approval": true
                            }
                        })),
                    )
                }).put(|State(st): State<Arc<Mutex<MockGitHubState>>>, Json(body): Json<serde_json::Value>| async move {
                    let mut state = st.lock().unwrap();
                    state.protection_writes.push(("PUT".into(), body.clone()));
                    if let Some(message) = &state.protection_write_error { return (StatusCode::FORBIDDEN, Json(serde_json::json!({"message":message}))); }
                    (StatusCode::OK, Json(body))
                }),
            )
            .route("/repos/{owner}/{repo}/branches/{branch}/protection/required_pull_request_reviews", axum::routing::patch(|State(st): State<Arc<Mutex<MockGitHubState>>>, Json(body): Json<serde_json::Value>| async move {
                let mut state = st.lock().unwrap();
                state.protection_writes.push(("PATCH".into(), body.clone()));
                if let Some(message) = &state.protection_write_error { return (StatusCode::FORBIDDEN, Json(serde_json::json!({"message":message}))); }
                (StatusCode::OK, Json(body))
            }))
            .route(
                "/repos/{owner}/{repo}/rules/branches/{branch}",
                get(|State(st): State<Arc<Mutex<MockGitHubState>>>| async move {
                    let guard = st.lock().unwrap();
                    if guard.rules_forbidden { return (StatusCode::FORBIDDEN, Json(serde_json::json!({"message": "private body"}))); }
                    match guard.rules_approvals {
                        Some(count) => (StatusCode::OK, Json(serde_json::json!([{"type":"pull_request", "parameters":{"required_approving_review_count":count}}]))),
                        None => (StatusCode::NOT_FOUND, Json(serde_json::json!({}))),
                    }
                }),
            )
            .route(
                "/repos/{owner}/{repo}/pulls",
                get(
                    |State(st): State<Arc<Mutex<MockGitHubState>>>,
                     Query(params): Query<HashMap<String, String>>| async move {
                        let guard = st.lock().unwrap();
                        let head = params.get("head").cloned().unwrap_or_default();
                        let matches: Vec<_> = guard
                            .prs
                            .iter()
                            .filter(|pr| {
                                pr.get("head_filter").and_then(|v| v.as_str()) == Some(head.as_str())
                            })
                            .cloned()
                            .collect();
                        Json(serde_json::Value::Array(matches))
                    },
                )
                .post(
                    |State(st): State<Arc<Mutex<MockGitHubState>>>,
                     AxumPath((owner, repo)): AxumPath<(String, String)>,
                     Json(body): Json<serde_json::Value>| async move {
                        let mut guard = st.lock().unwrap();
                        let num = (guard.prs.len() as u64) + 1;
                        let head_branch = body["head"].as_str().unwrap().to_owned();
                        let pr = serde_json::json!({
                            "number": num,
                            "node_id": format!("PR_node_{num}"),
                            "state": "open",
                            "html_url": format!("https://github.com/{owner}/{repo}/pull/{num}"),
                            "head": { "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" },
                            "head_filter": format!("{owner}:{head_branch}"),
                            "merged": false,
                            "mergeable": true,
                            "mergeable_state": "clean",
                            "auto_merge": null
                        });
                        guard.prs.push(pr.clone());
                        (StatusCode::CREATED, Json(pr))
                    },
                ),
            )
            .route(
                "/repos/{owner}/{repo}/pulls/{number}",
                get(
                    |State(st): State<Arc<Mutex<MockGitHubState>>>,
                     AxumPath((_, _, number)): AxumPath<(String, String, u64)>| async move {
                        let guard = st.lock().unwrap();
                        let pr = guard
                            .prs
                            .iter()
                            .find(|p| p["number"].as_u64() == Some(number))
                            .cloned()
                            .unwrap();
                        Json(pr)
                    },
                ),
            )
            .route(
                "/repos/{owner}/{repo}/pulls/{number}/reviews",
                get(|State(st): State<Arc<Mutex<MockGitHubState>>>| async move {
                    let guard = st.lock().unwrap();
                    Json(serde_json::Value::Array(guard.reviews.clone()))
                })
                .post(
                    |State(st): State<Arc<Mutex<MockGitHubState>>>,
                     headers: HeaderMap,
                     Json(body): Json<serde_json::Value>| async move {
                        let tok = bearer(&headers).unwrap_or_default();
                        let mut guard = st.lock().unwrap();
                        if tok != guard.reviewer_token && !(tok == guard.bot_token && body["event"] == "COMMENT") {
                            return (
                                StatusCode::FORBIDDEN,
                                Json(serde_json::json!({ "message": "review must use reviewer_token" })),
                            );
                        }
                        let id = (guard.reviews.len() as u64) + 100;
                        let review = serde_json::json!({
                            "id": id,
                            "state": if body["event"] == "APPROVE" { "APPROVED" } else if body["event"] == "COMMENT" { "COMMENTED" } else { "CHANGES_REQUESTED" },
                            "commit_id": body["commit_id"],
                            "body": body["body"],
                            "html_url": format!("https://github.com/o/r/pull/1#pullrequestreview-{id}"),
                            "submitted_at": "2026-11-27T00:00:00Z",
                            "user": { "login": "polyclave-reviewer" }
                        });
                        guard.reviews.push(review.clone());
                        (StatusCode::OK, Json(review))
                    },
                ),
            )
            .route(
                "/repos/{owner}/{repo}/commits/{sha}/status",
                get(|AxumPath((_,_,sha)):AxumPath<(String,String,String)>|async move {
                    Json(serde_json::json!({"sha":sha,"total_count":0,"statuses":[],"state":"pending"}))
                }),
            )
            .route(
                "/repos/{owner}/{repo}/commits/{sha}/check-runs",
                get(|| async {
                    Json(serde_json::json!({
                        "total_count": 1, "check_runs": [
                            {
                                "id": 10,
                                "head_sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "app":{"id":45},
                                "name": "ci / rust-test",
                                "status": "completed",
                                "conclusion": "success",
                                "html_url": "https://github.com/o/r/runs/10"
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/repos/{owner}/{repo}/issues/{number}/comments",
                get(|| async {
                    Json(serde_json::json!([
                        {
                            "id": 20,
                            "body": "Please also check Windows CI.",
                            "created_at": "2026-11-27T00:01:00Z",
                            "user": { "login": "maintainer" }
                        }
                    ]))
                }),
            )
            .route(
                "/graphql",
                post(
                    |State(st): State<Arc<Mutex<MockGitHubState>>>,
                     headers: HeaderMap,
                     Json(body): Json<serde_json::Value>| async move {
                        let tok = bearer(&headers).unwrap_or_default();
                        let mut guard = st.lock().unwrap();
                        if tok != guard.bot_token {
                            return (
                                StatusCode::FORBIDDEN,
                                Json(serde_json::json!({ "message": "graphql must use bot_token" })),
                            );
                        }
                        if let Some(err) = guard.fail_next_graphql.take() {
                            return (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "data": null,
                                    "errors": [{ "message": err }]
                                })),
                            );
                        }
                        let query = body["query"].as_str().unwrap_or_default().to_owned();
                        if query.contains("mergePullRequest(") {
                            let vars = &body["variables"];
                            guard.auto_merge_calls.push(("merge".into(), vars.clone()));
                            return (StatusCode::OK, Json(serde_json::json!({"data":{
                                "mergePullRequest":{"pullRequest":{
                                    "id":vars["pullRequestId"],"headRefOid":vars["expectedHeadOid"],"merged":true,
                                    "number":1,"baseRefName":"main","repository":{"nameWithOwner":"owner/repo"},
                                    "mergeCommit":{"oid":"f".repeat(40)}
                                }}
                            }})));
                        }
                        let op_name = if query.contains("enablePullRequestAutoMerge") {
                            for pr in &mut guard.prs {
                                if pr["node_id"] == body["variables"]["pullRequestId"] {
                                    pr["auto_merge"] = serde_json::json!({ "enabled_at": "2026-11-27T00:00:00Z" });
                                }
                            }
                            "enable"
                        } else {
                            for pr in &mut guard.prs {
                                if pr["node_id"] == body["variables"]["pullRequestId"] {
                                    pr["auto_merge"] = serde_json::Value::Null;
                                }
                            }
                            "disable"
                        };
                        guard
                            .auto_merge_calls
                            .push((op_name.to_owned(), body["variables"].clone()));
                        if op_name == "disable" {
                            return (StatusCode::OK, Json(serde_json::json!({
                                "data": {"disablePullRequestAutoMerge": {"pullRequest": {
                                    "id": body["variables"]["pullRequestId"],
                                    "merged": false, "autoMergeRequest": null
                                }}}
                            })));
                        }
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "data": {
                                    "pullRequest": { "id": body["variables"]["pullRequestId"] }
                                }
                            })),
                        )
                    },
                ),
            )
            .with_state(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn designated_merger_preflight_checks_permissions_and_identity() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot".into(),
            push: true,
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        for permission in ["write", "maintain", "admin"] {
            state.lock().unwrap().merger_permission = Some(permission.into());
            assert!(
                client
                    .preflight_designated_merger("owner/repo", "main", "person")
                    .await
                    .unwrap()
                    .passed
            );
        }
        for permission in [None, Some("read")] {
            state.lock().unwrap().merger_permission = permission.map(str::to_owned);
            let report = client
                .preflight_designated_merger("owner/repo", "main", "person")
                .await
                .unwrap();
            assert!(report
                .issues
                .contains(&"person cannot merge into owner/repo".to_owned()));
        }
        state.lock().unwrap().merger_permission = Some("write".into());
        let report = client
            .preflight_designated_merger("owner/repo", "main", "POLYCLAVE-BOT")
            .await
            .unwrap();
        assert!(report
            .issues
            .contains(&"the designated merger must be a different account".to_owned()));
        {
            let mut s = state.lock().unwrap();
            s.push = false;
            s.archived = true;
        }
        let report = client
            .preflight_designated_merger("owner/repo", "main", "person")
            .await
            .unwrap();
        assert!(report.issues.contains(&"repository is archived".to_owned()));
        assert!(report
            .issues
            .contains(&"token cannot push to repository".to_owned()));
    }

    #[test]
    fn branch_name_review_validation() {
        for name in [
            "",
            "/x",
            "x/",
            "x/../../other/repo/branches/main",
            "a//b",
            "./x",
            "-x",
            "a b",
            "a..b",
            "a\n",
            "a~b",
            "a^b",
            "a:b",
            "a?b",
            "a*b",
            "a[b",
            "a\\b",
        ] {
            assert!(!valid_branch_name(name), "{name:?}");
        }
        for name in ["release/1.2", "feat/x_y-z"] {
            assert!(valid_branch_name(name));
        }
    }

    #[tokio::test]
    async fn protection_review_regressions() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            branch_protected: true,
            protection_no_reviews: true,
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        assert!(matches!(
            client.apply_branch_protection("owner/repo", "main").await,
            Err(ScmError::ProtectionWithoutReviews)
        ));
        assert!(state.lock().unwrap().protection_writes.is_empty());
        for name in [
            "",
            "/x",
            "x/",
            "x/../../other/repo/branches/main",
            "a//b",
            "./x",
            "-x",
            "a b",
            "a..b",
            "a\n",
            "a~b",
            "a^b",
            "a:b",
            "a?b",
            "a*b",
            "a[b",
            "a\\b",
        ] {
            assert!(!valid_branch_name(name), "{name:?}");
            assert!(matches!(
                client.apply_branch_protection("owner/repo", name).await,
                Err(ScmError::InvalidBranchName)
            ));
        }
        for name in ["release/1.2", "feat/x_y-z"] {
            assert!(valid_branch_name(name));
        }
        {
            let mut s = state.lock().unwrap();
            s.protection_no_reviews = false;
            s.required_approvals = 2;
        }
        assert_eq!(
            client
                .apply_branch_protection("owner/repo", "main")
                .await
                .unwrap()
                .required_approving_review_count,
            2
        );
        assert_eq!(
            state.lock().unwrap().protection_writes[0].1["required_approving_review_count"],
            2
        );
        for (message, plan) in [
            ("UPGRADE required", true),
            ("plan permission denied", false),
        ] {
            state.lock().unwrap().protection_write_error = Some(message.into());
            assert!(
                matches!(client.apply_branch_protection("owner/repo", "main").await, Err(ScmError::ProtectionForbidden { plan: p }) if p == plan)
            );
        }
    }

    #[tokio::test]
    async fn apply_protection_preserves_reviews_and_handles_forbidden() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            branch_protected: true,
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        assert_eq!(
            client
                .apply_branch_protection("owner/repo", "main")
                .await
                .unwrap()
                .required_approving_review_count,
            1
        );
        assert_eq!(
            state.lock().unwrap().protection_writes[0],
            (
                "PATCH".into(),
                serde_json::json!({"required_approving_review_count":1,"dismiss_stale_reviews":true,"require_code_owner_reviews":false,"require_last_push_approval":true})
            )
        );
        state.lock().unwrap().branch_protected = false;
        client
            .apply_branch_protection("owner/repo", "main")
            .await
            .unwrap();
        assert_eq!(
            state.lock().unwrap().protection_writes[1],
            (
                "PUT".into(),
                serde_json::json!({"required_status_checks":null,"enforce_admins":false,"required_pull_request_reviews":{"required_approving_review_count":1},"restrictions":null})
            )
        );
        for (message, expected) in [("Upgrade your plan", true), ("permission denied", false)] {
            state.lock().unwrap().protection_error = Some(message.into());
            assert!(
                matches!(client.apply_branch_protection("owner/repo", "main").await, Err(ScmError::ProtectionForbidden { plan }) if plan == expected)
            );
        }
    }

    #[tokio::test]
    async fn single_account_preflight_detects_protection_and_rules_and_tolerates_unknown() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot".into(),
            push: true,
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        for rule in [false, true] {
            {
                let mut s = state.lock().unwrap();
                s.branch_protected = !rule;
                s.required_approvals = 1;
                s.rules_approvals = rule.then_some(1);
            }
            let report = client
                .preflight_repo("owner/repo", "main", ScmPolicy::SingleAccount)
                .await
                .unwrap();
            assert!(!report.passed);
            assert!(report.branch_protected && report.approval_required);
            assert_eq!(report.required_approving_review_count, 1);
            assert_eq!(report.issues, ["branch 'main' requires an approving review; single-account cannot provide one. Turn on protected-branch mode for owner/repo with a second account or a designated merger."]);
            assert!(state.lock().unwrap().prs.is_empty());
        }
        {
            let mut s = state.lock().unwrap();
            s.branch_protected = false;
            s.rules_approvals = None;
            s.protection_forbidden = true;
            s.rules_forbidden = true;
        }
        assert!(
            client
                .preflight_repo("owner/repo", "main", ScmPolicy::SingleAccount)
                .await
                .unwrap()
                .passed
        );
        {
            let mut s = state.lock().unwrap();
            s.protection_forbidden = false;
            s.rules_forbidden = false;
        }
        assert!(
            client
                .preflight_repo("owner/repo", "main", ScmPolicy::SingleAccount)
                .await
                .unwrap()
                .passed
        );
    }

    #[tokio::test]
    async fn single_account_preflight_requires_push_and_an_unarchived_repository() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot".into(),
            push: true,
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        let report = client
            .preflight_repo("owner/repo", "main", ScmPolicy::SingleAccount)
            .await
            .unwrap();
        assert!(report.passed, "{:?}", report.issues);
        state.lock().unwrap().archived = true;
        assert!(
            !client
                .preflight_repo("owner/repo", "main", ScmPolicy::SingleAccount)
                .await
                .unwrap()
                .passed
        );
        {
            let mut state = state.lock().unwrap();
            state.archived = false;
            state.push = false;
        }
        assert!(
            !client
                .preflight_repo("owner/repo", "main", ScmPolicy::SingleAccount)
                .await
                .unwrap()
                .passed
        );
    }

    #[tokio::test]
    async fn single_account_merge_chooses_allowed_method_and_pins_head() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot".into(),
            allow_merge_commit: true,
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        client
            .merge_single_account("owner/repo", "PR_1", "head-1")
            .await
            .unwrap();
        let state = state.lock().unwrap();
        assert_eq!(state.auto_merge_calls[0].1["expectedHeadOid"], "head-1");
        assert_eq!(state.auto_merge_calls[0].1["mergeMethod"], "MERGE");
    }

    #[tokio::test]
    async fn single_account_merge_rebase_fallback_and_no_method() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot".into(),
            allow_rebase_merge: true,
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        client
            .merge_single_account("owner/repo", "PR_1", "head-1")
            .await
            .unwrap();
        assert_eq!(
            state.lock().unwrap().auto_merge_calls[0].1["mergeMethod"],
            "REBASE"
        );
        state.lock().unwrap().allow_rebase_merge = false;
        let err = client
            .merge_single_account("owner/repo", "PR_1", "head-1")
            .await
            .unwrap_err();
        assert!(
            matches!(err, ScmError::Http { status: 409, ref message, .. } if message == "the repository allows no merge method; enable squash, merge or rebase merges")
        );
    }

    #[tokio::test]
    async fn publication_transport_checks_final_size_provenance_and_known_credentials() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "fixture-bot-value".into(),
            reviewer_token: "fixture-review-value".into(),
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("fixture-bot-value"),
                Some(SecretToken::new("fixture-review-value")),
            )
            .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        let review = SubmitReviewRequest {
            scm_policy: ScmPolicy::Strict,
            repo_slug: "owner/repo".into(),
            pr_number: 1,
            reviewed_sha: "a".repeat(40),
            vendor: "claude".into(),
            model: "model".into(),
            event: ReviewEvent::Approve,
            body: "Approved for src/lib.rs".into(),
        };
        for bad in [
            SubmitReviewRequest {
                body: "b".repeat(65_535),
                ..review.clone()
            },
            SubmitReviewRequest {
                body: "fixture-bot-value".into(),
                ..review.clone()
            },
            SubmitReviewRequest {
                model: "broken\nsource".into(),
                ..review.clone()
            },
            SubmitReviewRequest {
                reviewed_sha: "unknown".into(),
                ..review.clone()
            },
            SubmitReviewRequest {
                body: "[agent-reviewer · other/model · stale]".into(),
                ..review.clone()
            },
            SubmitReviewRequest {
                body: "   ".into(),
                ..review.clone()
            },
        ] {
            let err = client.submit_review(bad).await.unwrap_err();
            assert!(!err.to_string().contains("fixture-bot-value"));
        }
        let unsourced = OpenPrRequest {
            repo_slug: "owner/repo".into(),
            head_branch: "feat/one".into(),
            base_branch: "main".into(),
            title: "Heading".into(),
            body: "No candidate identity".into(),
        };
        assert!(client.open_or_find_pr(unsourced).await.is_err());
        assert!(state.lock().unwrap().prs.is_empty());
        assert!(state.lock().unwrap().reviews.is_empty());
        let submitted = client.submit_review(review).await.unwrap();
        assert_eq!(submitted.commit_id, "a".repeat(40));
        let guard = state.lock().unwrap();
        assert_eq!(guard.reviews.len(), 1);
        let body = guard.reviews[0]["body"].as_str().unwrap();
        assert_eq!(body.matches("[agent-reviewer · ").count(), 1);
        assert!(body.contains("Approved for src/lib.rs"));
    }

    #[tokio::test]
    async fn single_account_revise_review_is_a_comment() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot".into(),
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        client
            .submit_review(SubmitReviewRequest {
                scm_policy: ScmPolicy::SingleAccount,
                repo_slug: "owner/repo".into(),
                pr_number: 1,
                reviewed_sha: "a".repeat(40),
                vendor: "claude".into(),
                model: "model".into(),
                event: ReviewEvent::Comment,
                body: "Polyclave review verdict: revise\nPlease fix".into(),
            })
            .await
            .unwrap();
        let state = state.lock().unwrap();
        assert!(state.reviews[0]["body"]
            .as_str()
            .unwrap()
            .starts_with("Polyclave review verdict: revise\n"));
        assert_eq!(state.reviews[0]["state"], "COMMENTED");
    }

    #[tokio::test]
    async fn single_account_review_uses_bot_token_and_preserves_verdict_first() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot".into(),
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), None)
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        client
            .submit_review(SubmitReviewRequest {
                scm_policy: ScmPolicy::SingleAccount,
                repo_slug: "owner/repo".into(),
                pr_number: 1,
                reviewed_sha: "a".repeat(40),
                vendor: "claude".into(),
                model: "model".into(),
                event: ReviewEvent::Comment,
                body: "Polyclave review verdict: approve\nLooks good".into(),
            })
            .await
            .unwrap();
        let state = state.lock().unwrap();
        let body = state.reviews[0]["body"].as_str().unwrap();
        assert!(body.starts_with("Polyclave review verdict: approve\n"));
        assert!(body.contains(&format_agent_reviewer_marker(
            "claude",
            "model",
            &"a".repeat(40)
        )));
    }

    #[tokio::test]
    async fn strict_preflight_without_reviewer_token_reports_issue() {
        let client =
            GitHubScmClient::new(GitHubConfig::new(SecretToken::new("bot-secret-123"), None))
                .unwrap();
        let report = client
            .preflight_repo("owner/repo", "main", ScmPolicy::Strict)
            .await
            .unwrap();
        assert!(!report.passed);
        assert_eq!(
            report.issues,
            ["strict policy needs a separate reviewer account token"]
        );
    }

    #[tokio::test]
    async fn preflight_refuses_same_bot_and_reviewer_account() {
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: "bot-secret-123".into(),
            reviewer_token: "rev-secret-456".into(),
            same_user_mode: true,
            allow_auto_merge: true,
            allow_squash_merge: true,
            branch_protected: true,
            required_approvals: 1,
            ..Default::default()
        }));
        let base = spawn_mock_github(state).await;
        let client = GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-secret-123"),
                Some(SecretToken::new("rev-secret-456")),
            )
            .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();

        let err = client
            .preflight_repo("owner/repo", "main", ScmPolicy::Strict)
            .await
            .unwrap_err();
        assert!(matches!(err, ScmError::SameBotAndReviewerAccount { .. }));
    }

    #[tokio::test]
    async fn full_pr_lifecycle_review_pinning_auto_merge_and_token_redaction() {
        let bot_tok = "ghp_bot_super_secret_token_999";
        let rev_tok = "ghp_rev_super_secret_token_888";
        let state = Arc::new(Mutex::new(MockGitHubState {
            bot_token: bot_tok.into(),
            reviewer_token: rev_tok.into(),
            same_user_mode: false,
            allow_auto_merge: true,
            allow_squash_merge: true,
            branch_protected: true,
            required_approvals: 1,
            reviews: vec![serde_json::json!({
                "id": 1,
                "state": "COMMENTED",
                "commit_id": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "body": "Human feedback: please rename helper.",
                "submitted_at": "2026-11-27T00:00:00Z",
                "user": { "login": "human-dev" }
            })],
            ..Default::default()
        }));
        let base = spawn_mock_github(state.clone()).await;
        let cfg = GitHubConfig::new(SecretToken::new(bot_tok), Some(SecretToken::new(rev_tok)))
            .with_base_urls(&base, format!("{base}/graphql"));
        let client = GitHubScmClient::new(cfg.clone()).unwrap();

        // 0. Debug/Display never leaks tokens
        let cfg_dbg = format!("{cfg:?}");
        let cli_dbg = format!("{client:?}");
        assert!(!cfg_dbg.contains(bot_tok));
        assert!(!cfg_dbg.contains(rev_tok));
        assert!(!cli_dbg.contains(bot_tok));
        assert!(!cli_dbg.contains(rev_tok));

        // 1. Preflight passes
        let preflight = client
            .preflight_repo("owner/repo", "main", ScmPolicy::Strict)
            .await
            .unwrap();
        assert!(preflight.passed);
        assert_eq!(preflight.bot_login, "polyclave-bot");
        assert_eq!(preflight.reviewer_login, "polyclave-reviewer");

        // 2. Open PR, then find existing PR
        let body = publication::draft(
            "Stage 2 PR",
            "Automated PR",
            &"b".repeat(40),
            &"a".repeat(40),
        )
        .unwrap();
        let pr1 = client
            .open_or_find_pr(OpenPrRequest {
                repo_slug: "owner/repo".into(),
                head_branch: "polyclave/ra0000001".into(),
                base_branch: "main".into(),
                title: "Stage 2 PR".into(),
                body: body.clone(),
            })
            .await
            .unwrap();
        assert!(pr1.created);
        assert_eq!(pr1.number, 1);

        let pr2 = client
            .open_or_find_pr(OpenPrRequest {
                repo_slug: "owner/repo".into(),
                head_branch: "polyclave/ra0000001".into(),
                base_branch: "main".into(),
                title: "Stage 2 PR".into(),
                body,
            })
            .await
            .unwrap();
        assert!(!pr2.created);
        assert_eq!(pr2.node_id, pr1.node_id);

        // 3. Submit review with explicit commit_id and [agent-reviewer ...] marker
        let head_sha = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let rev = client
            .submit_review(SubmitReviewRequest {
                scm_policy: ScmPolicy::Strict,
                repo_slug: "owner/repo".into(),
                pr_number: pr1.number,
                reviewed_sha: head_sha.into(),
                vendor: "claude".into(),
                model: "claude-opus-4-5".into(),
                event: ReviewEvent::Approve,
                body: "LGTM after checking scope.".into(),
            })
            .await
            .unwrap();
        assert_eq!(rev.commit_id, head_sha);
        assert_eq!(rev.state, "APPROVED");

        // 4. Enable auto-merge with expectedHeadOid, then disable
        client
            .enable_auto_merge(&pr1.node_id, head_sha)
            .await
            .unwrap();
        let st_armed = client.get_pr_state("owner/repo", pr1.number).await.unwrap();
        assert!(st_armed.auto_merge_enabled);

        client.disable_auto_merge(&pr1.node_id).await.unwrap();
        let st_disarmed = client.get_pr_state("owner/repo", pr1.number).await.unwrap();
        assert!(!st_disarmed.auto_merge_enabled);

        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.auto_merge_calls.len(), 2);
            assert_eq!(guard.auto_merge_calls[0].0, "enable");
            assert_eq!(
                guard.auto_merge_calls[0].1["expectedHeadOid"],
                serde_json::json!(head_sha)
            );
            assert_eq!(
                guard.auto_merge_calls[0].1["mergeMethod"],
                serde_json::json!("SQUASH")
            );
            assert_eq!(guard.auto_merge_calls[1].0, "disable");
        }

        // 5. GraphQL error propagation (e.g. head OID mismatch)
        state.lock().unwrap().fail_next_graphql =
            Some("Head branch was modified. expectedHeadOid mismatch.".into());
        let gql_err = client
            .enable_auto_merge(&pr1.node_id, head_sha)
            .await
            .unwrap_err();
        assert!(matches!(gql_err, ScmError::GraphQl { .. }));

        // 6. List checks and comments + self-trigger marker classification
        let obs = client
            .list_pr_checks_and_comments("owner/repo", pr1.number, head_sha)
            .await
            .unwrap();
        assert_eq!(obs.check_runs.len(), 1);
        assert_eq!(obs.comments.len(), 1);
        assert_eq!(obs.reviews.len(), 2);
        assert!(!obs.reviews[0].is_agent_reviewer);
        assert!(obs.reviews[1].is_agent_reviewer);
        assert!(obs.reviews[1].body.contains(
            "[agent-reviewer · claude/claude-opus-4-5 · aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa]"
        ));
    }
}

#[cfg(test)]
mod branch_path_tests {
    use super::encode_branch_path;

    #[test]
    fn branch_names_cannot_change_the_rest_path() {
        assert_eq!(encode_branch_path("release/1.2_x-y"), "release/1.2_x-y");
        assert_eq!(encode_branch_path("a#b"), "a%23b");
        assert_eq!(encode_branch_path("50%off"), "50%25off");
        assert_eq!(encode_branch_path("x?y z"), "x%3Fy%20z");
        assert_eq!(encode_branch_path("é"), "%C3%A9");
    }
}

#[cfg(test)]
mod requests;

#[cfg(test)]
mod ci_evidence_tests;
