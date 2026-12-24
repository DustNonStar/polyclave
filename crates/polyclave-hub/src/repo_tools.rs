use crate::{Error, Result};
use polyclave_core::runs::RunManager;
use polyclave_proto::{AttemptStatus, EndReason, RunStatus, StuckCommandRecordDto};
use polyclave_store::{parse_review_report_verdict, run_telemetry::RunUsage};
use serde::Serialize;
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_FILE: usize = 256 * 1024;
const MAX_ENTRIES: usize = 10_000;
pub const MAX_RUN_REPORT_BYTES: usize = 32 * 1024;
/// The newest turns `get_run` lists. The total always covers every turn.
pub const MAX_RUN_USAGE_TURNS: usize = 20;

#[derive(Debug, Serialize)]
pub struct RunReportView {
    pub run_id: String,
    pub ticket_id: String,
    pub status: RunStatus,
    pub review_only: bool,
    pub current_attempt: u32,
    pub attempt_status: Option<AttemptStatus>,
    pub end_reason: Option<EndReason>,
    pub detail: Option<String>,
    pub blocked_reason: Option<String>,
    pub result_sha: Option<String>,
    pub observed_sha: Option<String>,
    pub report: Option<String>,
    pub report_present: bool,
    pub report_truncated: bool,
    pub verdict: Option<String>,
    pub missing_sections: Vec<String>,
    pub valid_review: Option<bool>,
    pub worker_claim: Option<String>,
    pub stuck_commands: Vec<StuckCommandRecordDto>,
    /// What the vendor reported and the host measured, numbers and labels
    /// only. `None` if it could not be read, which never fails the call.
    pub usage: Option<RunUsage>,
}

pub struct RepoScope(PathBuf);
impl RepoScope {
    /// Only call with the repository from the durable session, never a tool argument.
    pub fn from_registered(root: &Path) -> Result<Self> {
        let p = polyclave_os::canonical_real_path(root).map_err(|_| Error::Policy)?;
        if !p.is_dir() {
            return Err(Error::Policy);
        }
        Ok(Self(p))
    }
    pub fn root(&self) -> &Path {
        &self.0
    }
    pub fn matches_requested(&self, requested: &Path) -> Result<()> {
        let canonical = polyclave_os::canonical_real_path(requested).map_err(|_| Error::Policy)?;
        if canonical != self.0 {
            return Err(Error::Policy);
        }
        Ok(())
    }
    fn resolve(&self, rel: &Path) -> Result<PathBuf> {
        let mut target = self.0.clone();
        for component in rel.components() {
            let Component::Normal(part) = component else {
                return Err(Error::Policy);
            };
            let text = part.to_str().ok_or(Error::Policy)?;
            if !allow_component(text) {
                return Err(Error::Policy);
            }
            target.push(part);
            if fs::symlink_metadata(&target)
                .map_err(|_| Error::Policy)?
                .file_type()
                .is_symlink()
            {
                return Err(Error::Policy);
            }
        }
        let real = polyclave_os::canonical_real_path(&target).map_err(|_| Error::Policy)?;
        if !real.starts_with(&self.0) {
            return Err(Error::Policy);
        }
        Ok(real)
    }
    fn read_text(&self, rel: &Path) -> Result<String> {
        let path = self.resolve(rel)?;
        let metadata = fs::metadata(&path).map_err(|_| Error::Policy)?;
        if !metadata.is_file() || metadata.len() > MAX_FILE as u64 {
            return Err(Error::Policy);
        }
        let mut bytes = vec![];
        fs::File::open(path)
            .map_err(|_| Error::Policy)?
            .take((MAX_FILE + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Policy)?;
        if bytes.len() > MAX_FILE
            || bytes
                .iter()
                .any(|b| *b < 32 && !matches!(b, b'\n' | b'\r' | b'\t'))
        {
            return Err(Error::Policy);
        }
        let text = String::from_utf8(bytes).map_err(|_| Error::Policy)?;
        if text.contains("PRIVATE KEY-----") {
            return Err(Error::Policy);
        }
        Ok(text)
    }
    pub fn list_repo_files(
        &self,
        dir: Option<&Path>,
        pattern: Option<&str>,
    ) -> Result<Vec<String>> {
        let dir = dir.unwrap_or(Path::new(""));
        let start = self.resolve(dir)?;
        if !start.is_dir() {
            return Err(Error::Policy);
        }
        let glob = pattern
            .map(globset::Glob::new)
            .transpose()
            .map_err(|_| Error::Policy)?
            .map(|g| g.compile_matcher());
        let mut pending = vec![start];
        let mut scanned = 0;
        let mut matches = vec![];
        while let Some(directory) = pending.pop() {
            let mut files = fs::read_dir(directory)
                .map_err(|_| Error::Policy)?
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|_| Error::Policy)?;
            files.sort_by_key(fs::DirEntry::file_name);
            for entry in files {
                scanned += 1;
                if scanned > MAX_ENTRIES {
                    return Err(Error::Limit);
                }
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if !allow_component(name) {
                    continue;
                }
                let kind = entry.file_type().map_err(|_| Error::Policy)?;
                let absolute = entry.path();
                let relative = absolute.strip_prefix(&self.0).map_err(|_| Error::Policy)?;
                if kind.is_dir() && relative.components().count() <= 16 {
                    pending.push(absolute);
                } else if kind.is_file() && glob.as_ref().is_none_or(|g| g.is_match(relative)) {
                    matches.push(relative.to_str().ok_or(Error::Policy)?.replace('\\', "/"));
                }
            }
        }
        matches.sort_unstable();
        matches.truncate(500);
        Ok(matches)
    }
    pub fn read_repo_file(
        &self,
        rel: &Path,
        start: Option<usize>,
        end: Option<usize>,
    ) -> Result<String> {
        let start = start.unwrap_or(1);
        let end = end.unwrap_or_else(|| start.saturating_add(199));
        if start == 0 || end < start || end - start >= 200 {
            return Err(Error::Policy);
        }
        let text = self.read_text(rel)?;
        let result = text
            .lines()
            .skip(start - 1)
            .take(end - start + 1)
            .collect::<Vec<_>>()
            .join("\n");
        if result.len() > 64 * 1024 {
            return Err(Error::Limit);
        }
        Ok(result)
    }
    pub fn search_repo(&self, pattern: &str, glob: Option<&str>) -> Result<Vec<RepoMatch>> {
        if pattern.is_empty() || pattern.len() > 256 {
            return Err(Error::Policy);
        }
        let mut result = vec![];
        for rel in self.list_repo_files(None, glob)? {
            let Ok(text) = self.read_text(Path::new(&rel)) else {
                continue;
            };
            for (n, line) in text.lines().enumerate() {
                if line.contains(pattern) {
                    result.push(RepoMatch {
                        path: rel.clone(),
                        line: n + 1,
                        text: line[..line.floor_char_boundary(line.len().min(400))].to_owned(),
                    });
                    if result.len() == 100 {
                        return Ok(result);
                    }
                }
            }
        }
        Ok(result)
    }
    pub fn get_run_diff(&self, runs: &RunManager, id: &str) -> Result<(Vec<String>, String)> {
        let result = runs
            .read_review_diff(id, self.root(), |p| p.split('/').all(allow_component))
            .map_err(|e| Error::Refused(format!("run diff refused: {e}")))?;
        check_review_diff(&result.1)?;
        Ok(result)
    }

    pub fn get_run(
        &self,
        runs: &RunManager,
        caller_session: &str,
        caller_role: &str,
        id: &str,
    ) -> Result<RunReportView> {
        if !matches!(caller_role, "hub" | "manager") {
            return Err(Error::Refused("caller role is not allowed".into()));
        }
        let run = match runs.get(id) {
            Ok(run) => run,
            Err(polyclave_store::Error::NotFound) => {
                return Err(Error::Refused("run not found".into()));
            }
            Err(e) => return Err(Error::Refused(format!("run lookup refused: {e}"))),
        };
        let run_repo = polyclave_os::canonical_real_path(Path::new(&run.repo_cwd))
            .unwrap_or_else(|_| PathBuf::from(&run.repo_cwd));
        if run_repo != self.0 {
            return Err(Error::Refused(
                "run belongs to a different repository".into(),
            ));
        }
        if run.hub_session_id != caller_session {
            return Err(Error::Refused(
                "run belongs to a different hub session".into(),
            ));
        }

        let evidence = runs
            .evidence_for_run(&run)
            .map_err(|e| Error::Refused(format!("cannot load run evidence: {e}")))?;

        let details = runs
            .store
            .run_report_details(&run.id, run.current_attempt)
            .map_err(|e| Error::Refused(format!("cannot load run details: {e}")))?;

        let verdict = details.review_verdict.or_else(|| {
            details
                .report_text
                .as_deref()
                .and_then(parse_review_report_verdict)
                .map(str::to_owned)
        });
        let report_present = details.report_text.is_some();
        let missing_sections: Vec<String> = match details.report_text.as_deref() {
            Some(text) if details.review_only => crate::pr_gate::missing_review_sections(text)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        let valid_review = if details.review_only {
            Some(report_present && missing_sections.is_empty() && verdict.is_some())
        } else {
            None
        };
        let redact_opt =
            |text: Option<String>| text.map(|t| redact_run_text(&t, &details.turn_tokens));
        let redacted_report = redact_opt(details.report_text);
        let (report, report_truncated) = match redacted_report {
            Some(mut text) => {
                if text.len() > MAX_RUN_REPORT_BYTES {
                    let cut = text.floor_char_boundary(MAX_RUN_REPORT_BYTES);
                    text.truncate(cut);
                    (Some(text), true)
                } else {
                    (Some(text), false)
                }
            }
            None => (None, false),
        };

        let usage = runs
            .store
            .run_usage_telemetry(&run.id)
            .ok()
            .map(|mut usage| {
                let older = usage.turns.len().saturating_sub(MAX_RUN_USAGE_TURNS);
                usage.turns.drain(..older);
                usage
            });

        Ok(RunReportView {
            run_id: run.id,
            ticket_id: run.ticket_id,
            status: run.status,
            review_only: details.review_only,
            current_attempt: run.current_attempt,
            attempt_status: details.attempt_status,
            end_reason: details.end_reason,
            detail: redact_opt(run.detail),
            blocked_reason: redact_opt(evidence.blocked_reason),
            result_sha: run.result_sha,
            observed_sha: run.observed_sha,
            report,
            report_present,
            report_truncated,
            verdict,
            missing_sections,
            valid_review,
            worker_claim: redact_opt(evidence.worker_claim),
            stuck_commands: run.stuck_commands,
            usage,
        })
    }
}

pub(crate) fn redact_run_text(raw: &str, tokens: &[String]) -> String {
    let mut sanitized = raw.to_owned();
    for token in tokens {
        if !token.is_empty() {
            sanitized = sanitized.replace(token, "[redacted]");
        }
    }
    let mut bearer_redacted = String::with_capacity(sanitized.len());
    let mut rest = sanitized.as_str();
    while let Some(pos) = rest.to_ascii_lowercase().find("bearer ") {
        bearer_redacted.push_str(&rest[..pos]);
        bearer_redacted.push_str("Bearer [redacted]");
        let after = &rest[pos + "bearer ".len()..];
        let token_len = after
            .find(|c: char| c.is_whitespace())
            .unwrap_or(after.len());
        rest = &after[token_len..];
    }
    bearer_redacted.push_str(rest);
    let sanitized = bearer_redacted.replace("PRIVATE KEY-----", "[redacted-key]");
    crate::evolution::redact_text(&sanitized).0
}

pub(crate) fn check_review_diff(diff: &str) -> Result<()> {
    if diff.contains("PRIVATE KEY-----") {
        return Err(Error::Refused(
            "run diff contains private key material".into(),
        ));
    }
    Ok(())
}

fn allow_component(text: &str) -> bool {
    let s = text.to_ascii_lowercase();
    !(s.is_empty()
        || s == "."
        || s == ".."
        || s.contains([':', '\\'])
        || s.ends_with([' ', '.'])
        || s.starts_with(".env")
        || [".pem", ".key", ".p12", ".pfx"]
            .iter()
            .any(|end| s.ends_with(end))
        || s.starts_with("id_rsa")
        || s.starts_with("id_ed25519")
        || matches!(
            s.as_str(),
            ".git"
                | ".ssh"
                | ".aws"
                | ".gnupg"
                | ".netrc"
                | ".npmrc"
                | "credentials"
                | "auth.json"
                | "local-auth.token"
                | "node_modules"
                | "target"
                | ".venv"
                | "dist"
                | "build"
                | "vendor"
                | ".next"
                | "con"
                | "nul"
                | "prn"
                | "aux"
        ))
}

pub(crate) fn safe_repository_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 1024 && path.split('/').all(allow_component)
}
#[derive(Debug, Serialize)]
pub struct RepoMatch {
    pub path: String,
    pub line: usize,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn run_diff_refusal_names_private_key_material() {
        let diff = concat!("+-----BEGIN ", "PRIVATE KEY-----");
        assert!(check_review_diff(diff)
            .unwrap_err()
            .to_string()
            .contains("private key material"));
    }
    #[test]
    fn rejects_outside_symlink_secrets_and_binary_while_searching_in_bounds() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("ok.txt"), "one\nneedle\nthree").unwrap();
        fs::write(repo.join(".env.local"), "not surfaced").unwrap();
        fs::write(repo.join("data.bin"), [0, 77, 88]).unwrap();
        fs::write(
            repo.join("seemingly-text.txt"),
            concat!("-----BEGIN ", "PRIVATE KEY-----"),
        )
        .unwrap();
        polyclave_os::prepare_isolated_link(root.path(), &repo.join("outside")).unwrap();
        let r = RepoScope::from_registered(&repo).unwrap();
        assert!(r.matches_requested(root.path()).is_err());
        assert_eq!(
            r.read_repo_file(Path::new("ok.txt"), Some(2), Some(2))
                .unwrap(),
            "needle"
        );
        for path in [
            ".env.local",
            "data.bin",
            "seemingly-text.txt",
            "outside/repo/ok.txt",
            "../repo/ok.txt",
        ] {
            assert!(
                r.read_repo_file(Path::new(path), None, None).is_err(),
                "{path}"
            );
        }
        let listed = r.list_repo_files(None, None).unwrap();
        assert_eq!(listed, ["data.bin", "ok.txt", "seemingly-text.txt"]);
        let result = r.search_repo("needle", Some("*.txt")).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 2);
        assert!(r.search_repo("PRIVATE KEY", None).unwrap().is_empty());
    }

    #[test]
    fn get_run_returns_bounded_redacted_report_and_refuses_other_hub_or_repo() {
        use polyclave_core::mirror::MirrorManager;
        use polyclave_store::Store;
        use std::sync::Arc;

        let dir = tempfile::tempdir().unwrap();
        let repo_a = dir.path().join("repo-a");
        let repo_b = dir.path().join("repo-b");
        fs::create_dir_all(&repo_a).unwrap();
        fs::create_dir_all(&repo_b).unwrap();
        let repo_a = polyclave_os::canonical_real_path(&repo_a).unwrap();
        let repo_b = polyclave_os::canonical_real_path(&repo_b).unwrap();
        let repo_a_str = repo_a.to_string_lossy().into_owned();
        let repo_b_str = repo_b.to_string_lossy().into_owned();

        let store = Store::open(dir.path().join("db")).unwrap();
        let mirror = Arc::new(MirrorManager::new(dir.path()).unwrap());
        let runs = RunManager::new(store.clone(), mirror);

        let long_prefix = "x".repeat(MAX_RUN_REPORT_BYTES + 200);
        let sk_secret = format!("sk-{}", "x".repeat(24));
        let auth_header = format!("Authorization: {} {}", "Bearer", "x".repeat(24));
        let pem_header = concat!("-----BEGIN ", "PRIVATE KEY-----");
        let full_report = format!(
            "{long_prefix}\n{auth_header}\ntok=turn-tok-1\n{sk_secret}\n{pem_header}\nVERDICT: APPROVE WITH NITS\n1. Minor doc nit"
        );
        let repo_c = dir.path().join("repo-c");
        fs::create_dir_all(&repo_c).unwrap();
        let repo_c = polyclave_os::canonical_real_path(&repo_c).unwrap();
        let repo_c_str = repo_c.to_string_lossy().into_owned();
        store
            .write({
                let repo_a_str = repo_a_str.clone();
                let repo_b_str = repo_b_str.clone();
                let repo_c_str = repo_c_str.clone();
                let full_report = full_report.clone();
                move |db| {
                    db.execute_batch(
                        "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                         VALUES('p','Test','codex_cli','[]','now');",
                    )?;
                    db.execute(
                        "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('hub-a','Hub A','hub',?1,'p','default','now'),
                               ('hub-a2','Hub A2','hub',?3,'p','default','now'),
                               ('hub-b','Hub B','hub',?2,'p','default','now'),
                               ('w-1','W1','worker',?1,'p','default','now'),
                               ('w-2','W2','worker',?1,'p','default','now'),
                               ('w-3','W3','worker',?1,'p','default','now')",
                        [&repo_a_str, &repo_b_str, &repo_c_str],
                    )?;
                    db.execute(
                        "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                         VALUES('t-a','hub-a',?1,'T','{}','explicit_user','active','now','now')",
                        [&repo_a_str],
                    )?;
                    db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,review_only,status,current_attempt,accepted_attempt_id,result_source,created_at,updated_at)
                         VALUES('r-rev','t-a','hub-a','w-1','req-1',?1,'codex','review only','/m','main','base',1,'done',1,1,'agent','now','now'),
                               ('r-rev-empty','t-a','hub-a','w-3','req-3',?1,'codex','review only','/m','main','base',1,'interrupted',0,NULL,NULL,'now','now'),
                               ('r-blk','t-a','hub-a','w-2','req-2',?1,'codex','do work','/m','main','base',0,'needs_review',1,NULL,NULL,'now','now')",
                        [&repo_a_str],
                    )?;
                    db.execute(
                        "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,report_text,review_verdict,status,created_at,ended_at)
                         VALUES(1,'r-rev',1,'agent/r-rev/a1','/tmp/wt1',?1,'APPROVE WITH NITS','completed','now','now'),
                               (2,'r-blk',1,'agent/r-blk/a1','/tmp/wt2',NULL,NULL,'interrupted','now','now')",
                        [full_report],
                    )?;
                    db.execute(
                        "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,started_at,ended_at)
                         VALUES(1,'w-1','r-rev',1,'start','completed','authorized','h','b','turn-tok-1','exit','now','now'),
                               (2,'w-2','r-blk',2,'start','completed','authorized','h','b','turn-tok-2','exit','now','now')",
                        [],
                    )?;
                    let blocked_payload =
                        format!("{{\"reason\":\"blocked by {} secret-blk\"}}", "Bearer");
                    db.execute(
                        "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,error,created_at)
                         VALUES('r-blk',2,2,0,?1,'blocked','now')",
                        [blocked_payload],
                    )?;
                    Ok(())
                }
            })
            .unwrap();

        let scope_a = RepoScope::from_registered(&repo_a).unwrap();
        let scope_b = RepoScope::from_registered(&repo_b).unwrap();

        // Missing run, cross-repo, and cross-hub are refused with clear reasons.
        assert!(scope_a
            .get_run(&runs, "hub-a", "hub", "missing")
            .unwrap_err()
            .to_string()
            .contains("not found"));
        assert!(scope_b
            .get_run(&runs, "hub-b", "hub", "r-rev")
            .unwrap_err()
            .to_string()
            .contains("different repository"));
        assert!(scope_a
            .get_run(&runs, "hub-a2", "hub", "r-rev")
            .unwrap_err()
            .to_string()
            .contains("different hub session"));
        assert!(scope_a
            .get_run(&runs, "mgr-other", "manager", "r-rev")
            .unwrap_err()
            .to_string()
            .contains("different hub session"));
        for bad_role in ["worker", "admin", ""] {
            assert!(
                scope_a
                    .get_run(&runs, "hub-a", bad_role, "r-rev")
                    .unwrap_err()
                    .to_string()
                    .contains("caller role is not allowed"),
                "{bad_role}"
            );
        }
        assert_eq!(
            scope_a
                .get_run(&runs, "hub-a", "manager", "r-rev")
                .unwrap()
                .run_id,
            "r-rev"
        );

        // Owning Hub sees bounded, redacted report and full verdict.
        let view = scope_a.get_run(&runs, "hub-a", "hub", "r-rev").unwrap();
        assert_eq!(view.status, RunStatus::Done);
        assert!(view.review_only);
        assert_eq!(view.current_attempt, 1);
        assert_eq!(view.attempt_status, Some(AttemptStatus::Completed));
        assert_eq!(view.end_reason, Some(EndReason::Exit));
        assert_eq!(view.verdict.as_deref(), Some("APPROVE WITH NITS"));
        assert!(view.report_truncated);
        assert!(view.report.as_ref().unwrap().len() <= MAX_RUN_REPORT_BYTES);
        assert_eq!(view.ticket_id, "t-a");
        // A Run from before usage was recorded: its turn is missing, not free.
        let usage = view.usage.as_ref().unwrap();
        assert!(usage.turns.is_empty());
        assert_eq!(
            (usage.total.missing_turns, usage.total.complete),
            (1, false)
        );
        assert_eq!(
            serde_json::to_value(&view).unwrap()["usage"]["total"]["usage"]["input_tokens"],
            serde_json::json!({"value": null, "source": "unknown"})
        );
        assert_eq!(view.result_sha, None);

        // Short report with secrets verifies redaction directly.
        let short_sk = format!("sk-{}", "s".repeat(24));
        let short_bearer = format!("{} my-jwt", "Bearer");
        let short_pem = concat!("-----BEGIN ", "PRIVATE KEY-----");
        let short_report = format!(
            "{short_bearer} tok=turn-tok-1 {short_sk} {short_pem}\nVERDICT: APPROVE\n1. Verified callers"
        );
        store
            .write(move |db| {
                db.execute(
                    "UPDATE attempts SET report_text=?1, review_verdict=NULL WHERE id=1",
                    [short_report],
                )?;
                Ok(())
            })
            .unwrap();
        let clean = scope_a.get_run(&runs, "hub-a", "hub", "r-rev").unwrap();
        let text = clean.report.as_deref().unwrap();
        assert!(!clean.report_truncated);
        assert_eq!(clean.verdict.as_deref(), Some("APPROVE"));
        assert!(!text.contains("my-jwt"), "{text}");
        assert!(!text.contains("turn-tok-1"), "{text}");
        assert!(!text.contains(&short_sk), "{text}");
        assert!(!text.contains("PRIVATE KEY-----"), "{text}");
        assert!(text.contains("Bearer [redacted]"), "{text}");

        // Blocked non-review run exposes blocked_reason (also redacted) and end_reason.
        let blk = scope_a.get_run(&runs, "hub-a", "hub", "r-blk").unwrap();
        assert_eq!(blk.status, RunStatus::NeedsReview);
        assert_eq!(blk.end_reason, Some(EndReason::Exit));
        let blocked = blk.blocked_reason.as_deref().unwrap();
        assert!(!blocked.contains("secret-blk"), "{blocked}");
        assert!(blocked.contains("Bearer [redacted]"), "{blocked}");

        // A3 review completeness checks: missing sections & missing verdict are flagged,
        // while Runs with no report report `report_present: false`, `missing_sections: []`,
        // and `valid_review: Some(false)` only for review-only Runs (`None` for normal Runs).
        assert!(view.report_present);
        assert_eq!(
            view.missing_sections,
            vec![
                "## Callers".to_owned(),
                "## Safety constraints".to_owned(),
                "## Frequency claims".to_owned(),
            ]
        );
        assert_eq!(view.valid_review, Some(false));
        assert_eq!(clean.valid_review, Some(false));
        assert!(!blk.report_present);
        assert!(blk.missing_sections.is_empty());
        assert_eq!(blk.valid_review, None);

        let empty_rev = scope_a
            .get_run(&runs, "hub-a", "hub", "r-rev-empty")
            .unwrap();
        assert!(!empty_rev.report_present);
        assert_eq!(empty_rev.report, None);
        assert!(empty_rev.missing_sections.is_empty());
        assert_eq!(empty_rev.valid_review, Some(false));

        // Missing one section (`## Callers`) sets missing_sections and valid_review=false.
        let missing_one =
            "## Safety constraints\nok\n\n## Frequency claims\nok\n\nVERDICT: APPROVE";
        store
            .write(move |db| {
                db.execute(
                    "UPDATE attempts SET report_text=?1, review_verdict='APPROVE' WHERE id=1",
                    [missing_one],
                )?;
                Ok(())
            })
            .unwrap();
        let one_missing_view = scope_a.get_run(&runs, "hub-a", "hub", "r-rev").unwrap();
        assert_eq!(
            one_missing_view.missing_sections,
            vec!["## Callers".to_owned()]
        );
        assert_eq!(one_missing_view.valid_review, Some(false));

        // Complete sections without a valid VERDICT line -> missing_sections empty, valid_review=false.
        let missing_verdict =
            "## Callers\ncaller at a.rs:1\n\n## Safety constraints\nok\n\n## Frequency claims\nonce";
        store
            .write(move |db| {
                db.execute(
                    "UPDATE attempts SET report_text=?1, review_verdict=NULL WHERE id=1",
                    [missing_verdict],
                )?;
                Ok(())
            })
            .unwrap();
        let no_verdict_view = scope_a.get_run(&runs, "hub-a", "hub", "r-rev").unwrap();
        assert!(no_verdict_view.missing_sections.is_empty());
        assert_eq!(no_verdict_view.verdict, None);
        assert_eq!(no_verdict_view.valid_review, Some(false));

        // Truncated complete report evaluates missing_sections on the full report before truncation.
        let long_complete = format!(
            "## Callers\n{}\n\n## Safety constraints\nok\n\n## Frequency claims\n2nd, 10th, 100th ok\n\nVERDICT: APPROVE WITH NITS",
            "y".repeat(MAX_RUN_REPORT_BYTES + 200)
        );
        store
            .write(move |db| {
                db.execute(
                    "UPDATE attempts SET report_text=?1, review_verdict=NULL WHERE id=1",
                    [long_complete],
                )?;
                Ok(())
            })
            .unwrap();
        let complete_view = scope_a.get_run(&runs, "hub-a", "hub", "r-rev").unwrap();
        assert!(complete_view.report_present);
        assert!(complete_view.report_truncated);
        assert!(complete_view.missing_sections.is_empty());
        assert_eq!(complete_view.verdict.as_deref(), Some("APPROVE WITH NITS"));
        assert_eq!(complete_view.valid_review, Some(true));
    }
}
