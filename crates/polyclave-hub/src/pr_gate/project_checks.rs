//! Applies a project's registered check list (D37 `verification_policy`).
//!
//! The list is read only from the host store. Nothing here reads a definition
//! from the candidate, so a candidate cannot weaken its own checks.
use super::HostCheckCommand;
use polyclave_proto::PrGateDto;
use polyclave_store::{ProjectCheckExecutor, ProjectCheckPolicy, Store};
use std::path::Path;

pub(super) const NO_CONFIRMED_CHECKS_REASON: &str =
    "host checks not run: this project's check list has no confirmed host check";
pub(super) const UNREADABLE_LIST_REASON: &str =
    "host checks not run: this project's check list could not be read";

/// The store's platform names are the values of [`std::env::consts::OS`].
pub(super) const PLATFORM: &str = std::env::consts::OS;

/// What a registered list means for one candidate on this host.
pub(super) struct ProjectHostChecks {
    /// Confirmed host checks that apply here, with their ids, in list order.
    checks: Vec<(String, HostCheckCommand)>,
    /// The commands in `checks` that the user marked as tests, each once.
    pub tests: Vec<HostCheckCommand>,
    /// Why running `checks` would still leave required evidence missing.
    pub gap: Option<String>,
}

impl ProjectHostChecks {
    /// Two entries with the same command need only one run.
    pub fn commands(&self) -> Vec<HostCheckCommand> {
        let mut commands: Vec<HostCheckCommand> = Vec::new();
        for (_, command) in &self.checks {
            if !commands.contains(command) {
                commands.push(command.clone());
            }
        }
        commands
    }
}

/// `None` when the project never registered a list: the caller then keeps the
/// built-in checks. A list that cannot be read is a gap, never the built-in checks.
pub(super) fn for_candidate(
    store: &Store,
    repo_cwd: &str,
    touched: &[String],
) -> Option<ProjectHostChecks> {
    match store.get_project_checks(repo_cwd) {
        Ok(policy) => policy.map(|policy| select(&policy, Some(touched), PLATFORM)),
        Err(_) => Some(ProjectHostChecks {
            checks: Vec::new(),
            tests: Vec::new(),
            gap: Some(UNREADABLE_LIST_REASON.to_owned()),
        }),
    }
}

/// `touched` is `None` when the candidate's paths are unknown: every trigger
/// then counts as matched.
pub(super) fn select(
    policy: &ProjectCheckPolicy,
    touched: Option<&[String]>,
    platform: &str,
) -> ProjectHostChecks {
    let mut confirmed = policy
        .checks
        .iter()
        .filter(|check| check.confirmed && check.executor == ProjectCheckExecutor::Host)
        .peekable();
    if confirmed.peek().is_none() {
        return ProjectHostChecks {
            checks: Vec::new(),
            tests: Vec::new(),
            gap: Some(NO_CONFIRMED_CHECKS_REASON.to_owned()),
        };
    }
    let mut checks = Vec::new();
    let mut tests = Vec::new();
    let mut elsewhere = Vec::new();
    for check in confirmed {
        let triggered = check.trigger_paths.is_empty()
            || touched.is_none_or(|touched| {
                check
                    .trigger_paths
                    .iter()
                    .any(|prefix| touched.iter().any(|path| is_below(path, prefix)))
            });
        if !triggered {
            continue;
        }
        if !check.required_platforms.is_empty()
            && !check.required_platforms.iter().any(|p| p == platform)
        {
            elsewhere.push(check.id.as_str());
            continue;
        }
        let cwd = check.cwd.trim_end_matches('/');
        let command = HostCheckCommand {
            program: check.program.clone(),
            args: check.args.clone(),
            workdir_rel: (!cwd.is_empty()).then(|| cwd.to_owned()),
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        };
        if check.is_test && !tests.contains(&command) {
            tests.push(command.clone());
        }
        checks.push((check.id.clone(), command));
    }
    ProjectHostChecks {
        checks,
        tests,
        gap: (!elsewhere.is_empty()).then(|| {
            format!(
                "registered host checks not run on {platform}, they require another platform: {}",
                id_list(&elsewhere)
            )
        }),
    }
}

/// Matches whole path components: `src` covers `src/a.rs`, not `src2/a.rs`.
fn is_below(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn id_list(ids: &[&str]) -> String {
    const SHOWN: usize = 5;
    let shown = ids[..ids.len().min(SHOWN)].join(", ");
    match ids.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Finished checks are stored by their displayed command. An empty argument or
/// one with whitespace can display like another command, so its earlier result
/// must not stand in for a run.
pub(super) fn may_reuse_result(command: &HostCheckCommand) -> bool {
    let exact = |part: &str| !part.is_empty() && !part.contains(char::is_whitespace);
    command.args.iter().all(|arg| exact(arg)) && command.workdir_rel.as_deref().is_none_or(exact)
}

/// The store validated `cwd` as text. The candidate can still delete it or
/// replace it with a link that leaves the worktree.
pub(super) fn workdir_problem(worktree: &Path, command: &HostCheckCommand) -> Option<String> {
    let rel = command.workdir_rel.as_deref()?;
    let inside = polyclave_os::canonical_real_path(worktree)
        .ok()
        .zip(polyclave_os::canonical_real_path(&worktree.join(rel)).ok())
        .is_some_and(|(root, dir)| dir.is_dir() && dir.starts_with(root));
    (!inside).then(|| format!("check directory is missing or outside the candidate: {rel}"))
}

/// Why the host may not merge `gate` by itself, or `None` when the project has
/// no list or every required host check passed on exactly this head.
pub(super) fn automatic_merge_gap(store: &Store, gate: &PrGateDto) -> Option<String> {
    let run_id = gate.run_id.clone();
    let run = store.read(move |db| {
        Ok(db.query_row(
            "SELECT repo_cwd, mirror_remote FROM runs WHERE id=?1",
            [&run_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?)
    });
    let registered =
        run.and_then(|(repo, mirror)| Ok(store.get_project_checks(&repo)?.map(|p| (p, mirror))));
    let (policy, mirror) = match registered {
        Ok(None) => return None,
        Ok(Some(found)) => found,
        Err(_) => return Some(UNREADABLE_LIST_REASON.to_owned()),
    };
    let touched = polyclave_core::scope::read_touched_paths(
        Path::new(&mirror),
        &gate.base_sha,
        &gate.head_sha,
    )
    .ok();
    let required = select(&policy, touched.as_deref(), PLATFORM);
    if required.gap.is_some() {
        return required.gap;
    }
    let missing: Vec<&str> = required
        .checks
        .iter()
        .filter(|(_, command)| {
            let display = command.display_command();
            !gate.host_checks.iter().any(|done| {
                done.checked_sha == gate.head_sha
                    && done.command == display
                    && done.passed
                    && !done.skipped
            })
        })
        .map(|(id, _)| id.as_str())
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "automatic merge blocked: registered host checks did not run or pass: {}",
            id_list(&missing)
        )
    })
}
