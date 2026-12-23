//! Per-project verification check lists (D37 `verification_policy`).
//!
//! A list lives on the project's `project_settings` row, so deleting a project
//! and the deletion fence cover it. A `NULL` list means the project never
//! registered one, which is different from a registered empty list.
use crate::control_mode::repo_cwd_variants;
use crate::{now, Error, Result, Store};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

/// Values allowed in [`ProjectCheckEntry::required_platforms`].
pub const PROJECT_CHECK_PLATFORMS: &[&str] = &["macos", "windows", "linux"];

/// Larger manifests are ignored by [`suggest_project_checks`].
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectCheckExecutor {
    Host,
    Ci,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectCheckEntry {
    /// Unique within the project.
    pub id: String,
    pub name: String,
    /// A bare executable name or a repo-relative path. Never a shell line.
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Repo-relative, `/`-separated. Empty means the repository root.
    #[serde(default)]
    pub cwd: String,
    pub is_test: bool,
    /// Empty means every platform.
    #[serde(default)]
    pub required_platforms: Vec<String>,
    /// Repo-relative path prefixes. Empty means the check always runs.
    #[serde(default)]
    pub trigger_paths: Vec<String>,
    pub executor: ProjectCheckExecutor,
    #[serde(default)]
    pub confirmed: bool,
    /// Set by the store on every write. A value from the caller is ignored.
    #[serde(default)]
    pub updated_at: String,
}

/// A registered check list. `checks` may be empty: the project then has
/// explicitly no checks, which must not be read as "use the defaults".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCheckPolicy {
    pub repo_cwd: String,
    pub checks: Vec<ProjectCheckEntry>,
    pub updated_at: String,
}

/// The registered host checks that one candidate needs, in list order.
pub struct RequiredHostChecks<'a> {
    /// Can run on this platform.
    pub here: Vec<&'a ProjectCheckEntry>,
    /// Required, but only on other platforms.
    pub elsewhere: Vec<&'a ProjectCheckEntry>,
}

/// The text under which the host records a run of a check command.
pub fn check_display_command(program: &str, args: &[String], cwd: Option<&str>) -> String {
    let mut parts = Vec::with_capacity(1 + args.len());
    parts.push(program);
    parts.extend(args.iter().map(String::as_str));
    let joined = parts.join(" ");
    match cwd {
        Some(dir) => format!("{dir}: {joined}"),
        None => joined,
    }
}

impl ProjectCheckEntry {
    /// `cwd` without a trailing slash; `None` for the repository root.
    pub fn workdir(&self) -> Option<&str> {
        let cwd = self.cwd.trim_end_matches('/');
        (!cwd.is_empty()).then_some(cwd)
    }

    pub fn display_command(&self) -> String {
        check_display_command(&self.program, &self.args, self.workdir())
    }
}

impl ProjectCheckPolicy {
    /// The one selection rule for the gate that runs the checks and for the
    /// ledger that asks for their results. `touched` is `None` when the
    /// candidate's paths are unknown: every trigger then counts as matched.
    pub fn required_host_checks(
        &self,
        touched: Option<&[String]>,
        platform: &str,
    ) -> RequiredHostChecks<'_> {
        let (here, elsewhere) = self
            .checks
            .iter()
            .filter(|check| check.confirmed && check.executor == ProjectCheckExecutor::Host)
            .filter(|check| {
                check.trigger_paths.is_empty()
                    || touched.is_none_or(|touched| {
                        check
                            .trigger_paths
                            .iter()
                            .any(|prefix| touched.iter().any(|path| is_below(path, prefix)))
                    })
            })
            .partition(|check| {
                check.required_platforms.is_empty()
                    || check.required_platforms.iter().any(|p| p == platform)
            });
        RequiredHostChecks { here, elsewhere }
    }
}

/// Matches whole path components: `src` covers `src/a.rs`, not `src2/a.rs`.
fn is_below(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[derive(Serialize, Deserialize)]
struct StoredChecks {
    updated_at: String,
    checks: Vec<ProjectCheckEntry>,
}

/// Additive and idempotent, checked against the live schema. Runs after
/// `project_settings` exists.
pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    for (column, definition) in [
        ("verification_checks_json", "TEXT"),
        // 1: the row exists only for its check list, so the NOT NULL default
        // of `job_branch_host_checks_enabled` is not a choice by the user.
        (
            "host_checks_unset",
            "INTEGER NOT NULL DEFAULT 0 CHECK (host_checks_unset IN (0, 1))",
        ),
    ] {
        let present: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('project_settings') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )?;
        if !present {
            db.execute_batch(&format!(
                "ALTER TABLE project_settings ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    Ok(())
}

fn refuse(id: &str, problem: &str) -> Error {
    Error::InvalidDetail(format!("project check {id:?}: {problem}"))
}

/// Accepts only a `/`-separated path that stays below the repository root on
/// every platform. The caller handles the empty string.
fn is_repo_relative(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let body = path.strip_suffix('/').unwrap_or(path);
    !drive
        && path.trim() == path
        && !path.contains(|c: char| c == '\\' || c.is_control())
        && body
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// A bare name or a repo-relative path, optionally written as `./tool`.
fn is_plain_program(program: &str) -> bool {
    let path = program.strip_prefix("./").unwrap_or(program);
    is_repo_relative(path)
        && !path.ends_with('/')
        && !path.starts_with('-')
        && path
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+'))
}

fn validate(checks: &[ProjectCheckEntry]) -> Result<()> {
    let mut ids = HashSet::new();
    for check in checks {
        let id = check.id.as_str();
        if id.is_empty() || id.trim() != id || id.contains(char::is_control) {
            return Err(refuse(
                id,
                "id must be non-empty, without surrounding spaces or control characters",
            ));
        }
        if !ids.insert(id) {
            return Err(refuse(id, "id is used more than once"));
        }
        if check.name.trim().is_empty() || check.name.contains(char::is_control) {
            return Err(refuse(
                id,
                "name must be non-empty, without control characters",
            ));
        }
        if !is_plain_program(&check.program) {
            return Err(refuse(
                id,
                "program must be one executable name or repo-relative path, not a shell command",
            ));
        }
        if check.args.iter().any(|arg| arg.contains('\0')) {
            return Err(refuse(id, "args must not contain NUL"));
        }
        if !check.cwd.is_empty() && !is_repo_relative(&check.cwd) {
            return Err(refuse(
                id,
                "cwd must be a relative path inside the repository, or empty for its root",
            ));
        }
        for platform in &check.required_platforms {
            if !PROJECT_CHECK_PLATFORMS.contains(&platform.as_str()) {
                return Err(refuse(
                    id,
                    &format!(
                        "unknown platform {platform:?}; allowed: {}",
                        PROJECT_CHECK_PLATFORMS.join(", ")
                    ),
                ));
            }
        }
        // A pattern would never match as a prefix and silently skip the check.
        if check
            .trigger_paths
            .iter()
            .any(|path| !is_repo_relative(path) || path.contains(['*', '?']))
        {
            return Err(refuse(
                id,
                "trigger_paths must be relative path prefixes inside the repository, without wildcards",
            ));
        }
    }
    Ok(())
}

/// [`Store::get_project_checks`] inside a transaction that is already open.
pub(crate) fn load_project_checks(
    db: &Connection,
    repo_cwd: &str,
) -> Result<Option<ProjectCheckPolicy>> {
    let [canonical, canonical_raw, raw] = repo_cwd_variants(repo_cwd)?;
    let stored: Option<String> = db
        .query_row(
            "SELECT verification_checks_json FROM project_settings
             WHERE repo_cwd IN (?1, ?2, ?3) AND verification_checks_json IS NOT NULL
             ORDER BY CASE repo_cwd WHEN ?1 THEN 0 WHEN ?2 THEN 1 ELSE 2 END
             LIMIT 1",
            params![canonical, canonical_raw, raw],
            |r| r.get(0),
        )
        .optional()?;
    let Some(stored) = stored else {
        return Ok(None);
    };
    let StoredChecks { updated_at, checks } = serde_json::from_str(&stored)?;
    validate(&checks)?;
    Ok(Some(ProjectCheckPolicy {
        repo_cwd: canonical,
        checks,
        updated_at,
    }))
}

impl Store {
    /// `None` when the project never registered a check list. A damaged list
    /// is an error, never `None`, so it cannot turn into the defaults.
    pub fn get_project_checks(&self, repo_cwd: &str) -> Result<Option<ProjectCheckPolicy>> {
        self.read(|db| load_project_checks(db, repo_cwd))
    }

    /// Replaces the whole list, or changes nothing if one entry is invalid.
    pub fn set_project_checks(
        &self,
        repo_cwd: &str,
        checks: &[ProjectCheckEntry],
    ) -> Result<ProjectCheckPolicy> {
        let [canonical, canonical_raw, raw] = repo_cwd_variants(repo_cwd)?;
        validate(checks)?;
        let mut checks = checks.to_vec();
        self.write(move |db| {
            let updated_at = now(db)?;
            for check in &mut checks {
                check.updated_at.clone_from(&updated_at);
            }
            let stored = StoredChecks { updated_at, checks };
            // An alias row may still hold the host-check switch: keep the row.
            db.execute(
                "UPDATE project_settings SET verification_checks_json=NULL
                 WHERE repo_cwd IN (?2, ?3) AND repo_cwd != ?1",
                params![canonical, canonical_raw, raw],
            )?;
            db.execute(
                "INSERT INTO project_settings(repo_cwd, host_checks_unset, verification_checks_json, updated_at)
                 VALUES(?1, 1, ?2, ?3)
                 ON CONFLICT(repo_cwd) DO UPDATE SET
                   verification_checks_json=excluded.verification_checks_json,
                   updated_at=excluded.updated_at",
                params![canonical, serde_json::to_string(&stored)?, stored.updated_at],
            )?;
            Ok(ProjectCheckPolicy {
                repo_cwd: canonical,
                checks: stored.checks,
                updated_at: stored.updated_at,
            })
        })
    }
}

/// Reads a manifest directly below `root`. Links, devices, oversized and
/// non-UTF-8 files count as absent.
fn read_manifest(root: &Path, name: &str) -> Option<String> {
    let path = root.join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(&path)
        .ok()?
        .take(MAX_MANIFEST_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

fn suggestion(id: &str, name: &str, program: &str, args: &[&str]) -> ProjectCheckEntry {
    ProjectCheckEntry {
        id: id.to_owned(),
        name: name.to_owned(),
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: String::new(),
        is_test: id.ends_with("-test"),
        required_platforms: Vec::new(),
        trigger_paths: Vec::new(),
        executor: ProjectCheckExecutor::Host,
        confirmed: false,
        updated_at: String::new(),
    }
}

/// Proposes checks from the manifests at the repository root, in a fixed
/// order. It only reads files and never starts a process. Every entry is
/// unconfirmed and nothing is stored.
pub fn suggest_project_checks(repo_root: &Path) -> Vec<ProjectCheckEntry> {
    let exists = |name: &str| repo_root.join(name).is_file();
    let mut out = Vec::new();

    if read_manifest(repo_root, "Cargo.toml").is_some() {
        let locked: &[&str] = if exists("Cargo.lock") {
            &["--locked"]
        } else {
            &[]
        };
        let clippy = [
            &["clippy"][..],
            locked,
            &["--workspace", "--all-targets", "--", "-D", "warnings"],
        ]
        .concat();
        let test = [&["test"][..], locked, &["--workspace"]].concat();
        out.push(suggestion(
            "rust-fmt",
            "Rust format",
            "cargo",
            &["fmt", "--all", "--", "--check"],
        ));
        out.push(suggestion("rust-clippy", "Rust Clippy", "cargo", &clippy));
        out.push(suggestion("rust-test", "Rust tests", "cargo", &test));
    }

    let package = read_manifest(repo_root, "package.json")
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    if let Some(package) = package {
        let manager = if exists("pnpm-lock.yaml") {
            "pnpm"
        } else if exists("yarn.lock") {
            "yarn"
        } else if exists("bun.lock") || exists("bun.lockb") {
            "bun"
        } else {
            "npm"
        };
        // Only scripts that the project defines.
        for script in ["lint", "typecheck", "build", "test"] {
            let Some(body) = package["scripts"][script].as_str() else {
                continue;
            };
            // `npm init` writes a test script that always fails.
            if body.trim().is_empty() || body.contains("no test specified") {
                continue;
            }
            out.push(suggestion(
                &format!("node-{script}"),
                &format!("Node {script}"),
                manager,
                &["run", script],
            ));
        }
    }

    if let Some(text) = read_manifest(repo_root, "pyproject.toml") {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let (program, prefix): (&str, &[&str]) = if exists("uv.lock") {
            ("uv", &["run"])
        } else {
            (python, &["-m"])
        };
        if text
            .lines()
            .any(|line| line.trim_start().starts_with("[tool.ruff"))
        {
            let args = [prefix, &["ruff", "check", "."]].concat();
            out.push(suggestion("python-ruff", "Python Ruff", program, &args));
        }
        let args = [prefix, &["pytest"]].concat();
        out.push(suggestion("python-test", "Python tests", program, &args));
    }

    if read_manifest(repo_root, "go.mod").is_some() {
        out.push(suggestion("go-vet", "Go vet", "go", &["vet", "./..."]));
        out.push(suggestion("go-test", "Go tests", "go", &["test", "./..."]));
    }
    out
}
