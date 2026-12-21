//! SHA-bound GitHub checks. A short, failed or changing page cannot prove success.
use super::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const INCOMPLETE: ScmError = ScmError::InvalidResponse { op: "candidate_ci" };

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckSource {
    Run { app_id: Option<u64> },
    CommitStatus,
}

impl CheckRunInfo {
    pub(crate) fn ledger_id(&self) -> String {
        match self.source {
            CheckSource::Run { .. } => self.id.to_string(),
            // Each update to a legacy context gets another id. Keep a single
            // row for this context, distinct from an identically named check run.
            CheckSource::CommitStatus => {
                use sha2::{Digest, Sha256};
                let digest = format!("{:x}", Sha256::digest(self.name.as_bytes()));
                format!("status-{}", &digest[..32])
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RequiredCheck {
    pub context: String,
    #[serde(alias = "integration_id")]
    pub app_id: Option<i64>,
}

#[derive(Debug)]
pub struct CandidateCi {
    pub checks: Vec<CheckRunInfo>,
    pub required: Vec<RequiredCheck>,
}

#[derive(Deserialize)]
struct StatusPage {
    sha: String,
    state: String,
    total_count: usize,
    statuses: Vec<LegacyStatus>,
}
#[derive(Deserialize)]
struct LegacyStatus {
    id: u64,
    context: String,
    state: String,
    target_url: Option<String>,
}

impl GitHubScmClient {
    async fn list_statuses(&self, prefix: &str, head: &str) -> Result<Vec<CheckRunInfo>, ScmError> {
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        let mut expected = None;
        let mut failed = false;
        let mut pending = false;
        for page in 1..=MAX_CHECK_RUN_PAGES {
            let value = self
                .readonly_json(
                    &format!("{prefix}/status?per_page=100&page={page}"),
                    "list_commit_statuses",
                )
                .await?;
            let current: StatusPage =
                serde_json::from_value(value).map_err(|_| ScmError::InvalidResponse {
                    op: "list_commit_statuses",
                })?;
            let signature = (current.total_count, current.state.clone());
            if current.sha != head
                || *expected.get_or_insert_with(|| signature.clone()) != signature
            {
                return Err(INCOMPLETE);
            }
            let received = current.statuses.len();
            for entry in current.statuses {
                let name = entry.context.to_ascii_lowercase();
                if !valid_name(&name) || !seen.insert(name.clone()) {
                    return Err(INCOMPLETE);
                }
                let conclusion = match entry.state.as_str() {
                    "success" => Some("success".to_owned()),
                    "error" | "failure" => {
                        failed = true;
                        Some("failure".to_owned())
                    }
                    "pending" => {
                        pending = true;
                        None
                    }
                    _ => return Err(INCOMPLETE),
                };
                rows.push(CheckRunInfo {
                    source: CheckSource::CommitStatus,
                    id: entry.id,
                    name,
                    status: if conclusion.is_some() {
                        "completed"
                    } else {
                        "pending"
                    }
                    .to_owned(),
                    conclusion,
                    html_url: entry.target_url,
                });
            }
            if rows.len() == current.total_count {
                let aggregate = if failed {
                    "failure"
                } else if pending || rows.is_empty() {
                    "pending"
                } else {
                    "success"
                };
                if current.state == aggregate {
                    return Ok(rows);
                }
                return Err(INCOMPLETE);
            }
            if received == 0 || rows.len() > current.total_count {
                break;
            }
        }
        Err(INCOMPLETE)
    }

    pub(super) async fn read_commit_checks(
        &self,
        repo: &str,
        head: &str,
    ) -> Result<(Vec<CheckRunInfo>, bool), ScmError> {
        let prefix = format!("/repos/{repo}/commits/{head}");
        let mut checks = Vec::new();
        let mut seen = HashSet::new();
        let mut expected = None;
        for page in 1..=MAX_CHECK_RUN_PAGES {
            let path = format!("{prefix}/check-runs?per_page=100&page={page}");
            let value = match self.readonly_json(&path, "list_check_runs").await {
                Ok(value) => value,
                Err(err) if page == 1 => return Err(err),
                Err(_) => break,
            };
            let response: GitHubCheckRunsResponse = match serde_json::from_value(value) {
                Ok(response) => response,
                Err(_) if page == 1 => {
                    return Err(ScmError::InvalidResponse {
                        op: "list_check_runs",
                    })
                }
                Err(_) => break,
            };
            let received = response.check_runs.len();
            let Some(total) = response.total_count else {
                break;
            };
            if *expected.get_or_insert(total) != total {
                break;
            }
            for run in response.check_runs {
                if run.head_sha.as_deref() != Some(head)
                    || !valid_name(&run.name)
                    || !seen.insert(run.id)
                {
                    return Ok((latest_checks_per_name(checks), false));
                }
                checks.push(CheckRunInfo {
                    source: CheckSource::Run {
                        app_id: run.app.map(|app| app.id),
                    },
                    id: run.id,
                    name: run.name,
                    status: run.status,
                    conclusion: run.conclusion,
                    html_url: run.html_url,
                });
            }
            if checks.len() as u64 == total {
                // Keep comments and reviews observable even when the bot lacks
                // access to commit statuses. Do not mark that SHA green.
                if let Ok(statuses) = self.list_statuses(&prefix, head).await {
                    checks.extend(statuses);
                    return Ok((latest_checks_per_name(checks), true));
                }
                break;
            }
            if received == 0 || total < checks.len() as u64 {
                break;
            }
        }
        Ok((latest_checks_per_name(checks), false))
    }

    pub(super) async fn required_ci(
        &self,
        repo: &str,
        base: &str,
    ) -> Result<Vec<RequiredCheck>, ScmError> {
        if !valid_branch_name(base) {
            return Err(ScmError::InvalidBranchName);
        }
        let path = encode_component(base);
        let branch = format!("/repos/{repo}/branches/{path}");
        let mut required = Vec::new();
        let protection = self
            .readonly_json(&format!("{branch}/protection"), "ci_protection")
            .await;
        match protection {
            Ok(value) => {
                let object = value.as_object().ok_or(INCOMPLETE)?;
                if let Some(checks) = object
                    .get("required_status_checks")
                    .filter(|v| !v.is_null())
                {
                    let contexts = checks
                        .get("contexts")
                        .and_then(Value::as_array)
                        .ok_or(INCOMPLETE)?;
                    for item in contexts {
                        required.push(RequiredCheck {
                            context: item.as_str().ok_or(INCOMPLETE)?.to_owned(),
                            app_id: None,
                        });
                    }
                    if let Some(entries) = checks.get("checks") {
                        required.extend(parse_required(entries)?);
                    }
                } else if !object.contains_key("required_status_checks")
                    && !object.contains_key("url")
                {
                    return Err(INCOMPLETE);
                }
            }
            // A missing/hidden branch and a known unprotected branch both
            // yield 404 for /protection. Only the latter is affirmative evidence.
            Err(ScmError::Http { status: 404, .. }) => {
                let info = self.readonly_json(&branch, "ci_branch").await?;
                if info["name"] != base || info["protected"] != false {
                    return Err(INCOMPLETE);
                }
            }
            Err(err) => return Err(err),
        }
        for page in 1..=MAX_CHECK_RUN_PAGES {
            let rules = self
                .readonly_json(
                    &format!("/repos/{repo}/rules/branches/{path}?per_page=100&page={page}"),
                    "ci_rules",
                )
                .await?;
            let entries = rules.as_array().ok_or(INCOMPLETE)?;
            for rule in entries {
                match rule["type"].as_str().ok_or(INCOMPLETE)? {
                    "required_status_checks" => required.extend(parse_required(
                        &rule["parameters"]["required_status_checks"],
                    )?),
                    // These are not CI sources. The merge-state check and the
                    // service still enforce them. Unknown rules, deployments,
                    // workflows and code scanning need separate evidence.
                    "creation"
                    | "update"
                    | "deletion"
                    | "required_linear_history"
                    | "required_signatures"
                    | "pull_request"
                    | "non_fast_forward"
                    | "commit_message_pattern"
                    | "commit_author_email_pattern"
                    | "committer_email_pattern"
                    | "branch_name_pattern"
                    | "tag_name_pattern"
                    | "file_path_restriction"
                    | "max_file_path_length"
                    | "file_extension_restriction"
                    | "max_file_size" => {}
                    _ => return Err(INCOMPLETE),
                }
            }
            if entries.len() < 100 {
                if required.iter().any(|r| {
                    !valid_name(&r.context) || matches!(r.app_id,Some(id) if id < -1 || id==0)
                }) {
                    return Err(INCOMPLETE);
                }
                return Ok(required);
            }
        }
        Err(INCOMPLETE)
    }
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 200 && !name.chars().any(char::is_control)
}

fn parse_required(value: &Value) -> Result<Vec<RequiredCheck>, ScmError> {
    serde_json::from_value(value.clone()).map_err(|_| INCOMPLETE)
}

#[derive(Hash, Eq, PartialEq)]
enum CheckKey {
    Run { app_id: Option<u64>, name: String },
    Status(String),
}

fn latest_checks_per_name(checks: Vec<CheckRunInfo>) -> Vec<CheckRunInfo> {
    let mut out: Vec<CheckRunInfo> = Vec::with_capacity(checks.len());
    let mut index: HashMap<CheckKey, usize> = HashMap::with_capacity(checks.len());
    for check in checks {
        let name = check.name.to_ascii_lowercase();
        let key = match check.source {
            CheckSource::Run { app_id } => CheckKey::Run { app_id, name },
            CheckSource::CommitStatus => CheckKey::Status(name),
        };
        if let Some(&slot) = index.get(&key) {
            if check.id >= out[slot].id {
                out[slot] = check;
            }
        } else {
            index.insert(key, out.len());
            out.push(check);
        }
    }
    out
}
