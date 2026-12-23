//! Registered project check lists through the real gate and store.
#[cfg(unix)]
use super::super::project_checks::workdir_problem;
use super::super::project_checks::{
    may_reuse_result, select, NO_CONFIRMED_CHECKS_REASON, PLATFORM, UNREADABLE_LIST_REASON,
};
use super::*;
use polyclave_store::{ProjectCheckEntry, ProjectCheckExecutor, ProjectCheckPolicy};

const JOB: &str = "lead/project-checks";

/// Stands in for the sandbox: records what the gate asks for. Its own list is
/// the built-in one, as in production.
#[derive(Default)]
struct Recorder(Mutex<Vec<HostCheckCommand>>);

impl HostCheckRunner for Recorder {
    fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
        ci_aligned_host_checks()
    }
    fn sandbox_available(&self) -> bool {
        true
    }
    fn run_check<'a>(
        &'a self,
        _worktree_path: &'a Path,
        _base_sha: &'a str,
        _head_sha: &'a str,
        cmd: &'a HostCheckCommand,
    ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
        self.0.lock().unwrap().push(cmd.clone());
        Box::pin(async move {
            Ok(HostCheckOutcome {
                command: cmd.display_command(),
                exit_status: 0,
                output: "ok".into(),
                passed: true,
            })
        })
    }
}

fn check(id: &str) -> ProjectCheckEntry {
    ProjectCheckEntry {
        id: id.into(),
        name: id.into(),
        program: "tool".into(),
        args: vec![id.into()],
        cwd: String::new(),
        is_test: false,
        required_platforms: Vec::new(),
        trigger_paths: Vec::new(),
        executor: ProjectCheckExecutor::Host,
        confirmed: true,
        updated_at: String::new(),
    }
}

fn unconfirmed(id: &str) -> ProjectCheckEntry {
    ProjectCheckEntry {
        confirmed: false,
        ..check(id)
    }
}

fn triggered_by(id: &str, prefix: &str) -> ProjectCheckEntry {
    ProjectCheckEntry {
        trigger_paths: vec![prefix.into()],
        ..check(id)
    }
}

fn on_ci(id: &str) -> ProjectCheckEntry {
    ProjectCheckEntry {
        executor: ProjectCheckExecutor::Ci,
        ..check(id)
    }
}

fn on_platforms(id: &str, platforms: &[&str]) -> ProjectCheckEntry {
    ProjectCheckEntry {
        required_platforms: platforms.iter().map(|p| (*p).to_owned()).collect(),
        ..check(id)
    }
}

fn other_platform() -> &'static str {
    if PLATFORM == "windows" {
        "macos"
    } else {
        "windows"
    }
}

fn register(fix: &JobScratchFixture, checks: &[ProjectCheckEntry]) {
    fix.store
        .set_project_checks(fix.repo.to_str().unwrap(), checks)
        .unwrap();
}

async fn run_job_gate(
    fix: &JobScratchFixture,
    check_runner: Option<Arc<dyn HostCheckRunner>>,
) -> PrGateDto {
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve; 2]),
            seen: Mutex::default(),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::default(),
        }),
        check_runner,
    };
    let mut req = job_branch_request(fix, JOB, &fix.c2_sha, ScmPolicy::LocalOnly);
    req.touched_paths = vec!["**".into()];
    // A candidate that touches a root manifest is high risk and needs two seats.
    req.reviewers.push(candidate::second_seat());
    run_pr_gate(&deps, req).await.unwrap()
}

/// The finished gate and the first argument of every command that ran.
async fn gate_and_runs(fix: &JobScratchFixture) -> (PrGateDto, Vec<String>) {
    let recorder = Arc::new(Recorder::default());
    let gate = run_job_gate(fix, Some(recorder.clone())).await;
    let ran = recorder.0.lock().unwrap();
    (gate, ran.iter().map(|c| c.args[0].clone()).collect())
}

#[tokio::test]
async fn unconfigured_project_keeps_the_built_in_checks() {
    let fix = setup_job_branch_scratch(JOB);
    let recorder = Arc::new(Recorder::default());
    let gate = run_job_gate(&fix, Some(recorder.clone())).await;
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.status_detail, None);
    assert_eq!(*recorder.0.lock().unwrap(), ci_aligned_host_checks());
}

#[tokio::test]
async fn configured_project_runs_only_confirmed_matching_host_checks() {
    let fix = setup_job_branch_scratch(JOB);
    register(
        &fix,
        &[
            check("always"),
            triggered_by("sources", "src/"),
            triggered_by("docs", "docs"),
            // `src/one.rs` is touched, but this is not one of its directories.
            triggered_by("partial-name", "src/on"),
            unconfirmed("suggested"),
            on_ci("remote"),
            on_platforms("here", &[PLATFORM, other_platform()]),
        ],
    );
    let (gate, ran) = gate_and_runs(&fix).await;
    assert_eq!(ran, ["always", "sources", "here"]);
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.status_detail, None);
    let recorded: Vec<_> = gate
        .host_checks
        .iter()
        .map(|c| c.command.as_str())
        .collect();
    assert_eq!(recorded, ["tool always", "tool sources", "tool here"]);
    assert!(gate.host_checks.iter().all(|c| c.passed && !c.skipped));
}

#[tokio::test]
async fn a_required_check_for_another_platform_is_reported_as_a_gap() {
    let fix = setup_job_branch_scratch(JOB);
    register(
        &fix,
        &[
            check("always"),
            on_platforms("elsewhere", &[other_platform()]),
        ],
    );
    let (gate, ran) = gate_and_runs(&fix).await;
    assert_eq!(ran, ["always"]);
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    let detail = gate.status_detail.unwrap();
    assert!(detail.ends_with("another platform: elsewhere"), "{detail}");
}

#[tokio::test]
async fn a_list_without_confirmed_host_checks_runs_nothing_and_says_so() {
    for checks in [
        vec![],
        vec![unconfirmed("suggested")],
        vec![on_ci("remote")],
    ] {
        let fix = setup_job_branch_scratch(JOB);
        register(&fix, &checks);
        let (gate, ran) = gate_and_runs(&fix).await;
        assert!(ran.is_empty(), "{ran:?}");
        assert!(gate.host_checks.is_empty());
        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
        assert_eq!(
            gate.status_detail.as_deref(),
            Some(NO_CONFIRMED_CHECKS_REASON)
        );
        assert!(fix
            .store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .any(|m| m.text.contains(NO_CONFIRMED_CHECKS_REASON)));
    }
}

#[tokio::test]
async fn a_damaged_list_never_falls_back_to_the_built_in_checks() {
    let fix = setup_job_branch_scratch(JOB);
    register(&fix, &[check("always")]);
    fix.store
        .write(|db| {
            db.execute(
                "UPDATE project_settings SET verification_checks_json='{'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let (gate, ran) = gate_and_runs(&fix).await;
    assert!(ran.is_empty(), "{ran:?}");
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.status_detail.as_deref(), Some(UNREADABLE_LIST_REASON));
}

#[tokio::test]
async fn a_candidate_cannot_change_its_own_checks() {
    // Every manifest that suggestions read, plus a list the candidate made up.
    let fix = setup_job_branch_scratch_with(
        JOB,
        &[
            ("package.json", r#"{"scripts":{"test":"true"}}"#),
            ("Cargo.toml", "[workspace]\nmembers = []\n"),
            ("go.mod", "module fixture\n"),
            ("project_checks.json", r#"{"updated_at":"now","checks":[]}"#),
        ],
    );
    register(
        &fix,
        &[
            check("strict"),
            triggered_by("manifest", "package.json"),
            unconfirmed("suggested"),
        ],
    );
    let before = fix
        .store
        .get_project_checks(fix.repo.to_str().unwrap())
        .unwrap();
    let (_, ran) = gate_and_runs(&fix).await;
    assert_eq!(ran, ["strict", "manifest"]);
    assert_eq!(
        fix.store
            .get_project_checks(fix.repo.to_str().unwrap())
            .unwrap(),
        before
    );
}

#[tokio::test]
async fn a_missing_check_directory_fails_the_check_instead_of_skipping_it() {
    let fix = setup_job_branch_scratch(JOB);
    register(
        &fix,
        &[ProjectCheckEntry {
            cwd: "removed/ui/".into(),
            ..check("ui")
        }],
    );
    let (gate, ran) = gate_and_runs(&fix).await;
    assert!(ran.is_empty(), "{ran:?}");
    assert_eq!(gate.status, PrGateStatus::AwaitingChecks, "{gate:?}");
    assert_eq!(
        gate.status_detail.as_deref(),
        Some("host check failed: removed/ui: tool ui")
    );
    assert!(!gate.host_checks[0].passed);
}

#[cfg(unix)]
#[test]
fn a_check_directory_may_not_leave_the_candidate_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let worktree = dir.path().join("worktree");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(worktree.join("real")).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, worktree.join("escape")).unwrap();
    std::os::unix::fs::symlink("real", worktree.join("alias")).unwrap();
    let problem = |cwd: &str| {
        workdir_problem(
            &worktree,
            &HostCheckCommand {
                program: "tool".into(),
                args: Vec::new(),
                workdir_rel: Some(cwd.into()),
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        )
    };
    assert_eq!(problem("real"), None);
    assert_eq!(problem("alias"), None);
    assert!(problem("escape").is_some());
}

/// No injected runner, as in the daemon: the gate builds its own one from the
/// registered list and runs it in the OS sandbox.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn registered_checks_run_in_the_sandboxed_candidate_worktree() {
    let fix = setup_job_branch_scratch(JOB);
    register(
        &fix,
        &[
            ProjectCheckEntry {
                program: "sh".into(),
                args: vec!["-c".into(), "test -f two.rs && echo ran-in-src".into()],
                cwd: "src".into(),
                ..check("candidate-file")
            },
            ProjectCheckEntry {
                program: "sh".into(),
                args: vec!["-c".into(), "exit 3".into()],
                ..check("failing")
            },
        ],
    );
    let gate = run_job_gate(&fix, None).await;
    if !host_check_sandbox_available() {
        // For example inside a Worker's own sandbox: nothing may run at all.
        assert_eq!(gate.status_detail.as_deref(), Some(NO_SANDBOX_REASON));
        assert!(gate.host_checks.is_empty());
        return;
    }
    assert_eq!(gate.status, PrGateStatus::AwaitingChecks, "{gate:?}");
    assert_eq!(gate.host_checks.len(), 2, "{gate:?}");
    assert!(gate.host_checks[0].passed);
    assert!(gate.host_checks[0].output.contains("ran-in-src"));
    assert_eq!(gate.host_checks[1].exit_status, 3);
}

/// A reviewed per-run gate in `direct` merge mode, up to its remote CI result.
async fn direct_gate() -> (GitFixture, Arc<RacingScm>, PrGateDto) {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/direct.rs", "direct");
    let mirror = fix.mirror.to_str().unwrap().to_owned();
    fix.store
        .write(move |db| {
            db.execute("UPDATE runs SET mirror_remote=?1", [&mirror])?;
            Ok(())
        })
        .unwrap();
    fix.store
        .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: None,
            merger_login: None,
            merge_mode: Some(polyclave_proto::MergeMode::Direct),
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
    let deps = arming_deps(&fix, scm.clone()).await;
    let mut req = range_request(&fix, &head, "polyclave/direct");
    req.scm_policy = ScmPolicy::SingleAccount;
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingChecks, "{gate:?}");
    (fix, scm, gate)
}

async fn ci_passed(fix: &GitFixture, scm: &RacingScm, gate: &PrGateDto) -> PrGateDto {
    let details = PrChecksAndComments {
        check_runs: passing_ci().await.unwrap().checks,
        checks_complete: true,
        comments: Vec::new(),
        reviews: Vec::new(),
    };
    let gate = fix.store.pr_gate(&gate.id).unwrap();
    auto_merge_checked_gate(&fix.store, scm, &gate, &gate.head_sha, &details)
        .await
        .unwrap()
}

fn record(fix: &GitFixture, gate: &PrGateDto, sha: &str, passed: bool, skipped: bool) {
    fix.store
        .record_pr_gate_check(
            &gate.id,
            NewPrGateCheck {
                checked_sha: sha.into(),
                command: "tool strict".into(),
                exit_status: i32::from(!passed),
                output: String::new(),
                passed,
                skipped,
            },
        )
        .unwrap();
}

#[tokio::test]
async fn automatic_merge_is_blocked_while_the_registered_list_has_a_gap() {
    let not_run = "automatic merge blocked: registered host checks did not run or pass: strict";
    for (checks, detail) in [
        (vec![], NO_CONFIRMED_CHECKS_REASON),
        (vec![unconfirmed("strict")], NO_CONFIRMED_CHECKS_REASON),
        (vec![on_ci("strict")], NO_CONFIRMED_CHECKS_REASON),
        (vec![check("strict")], not_run),
        (vec![triggered_by("strict", "src")], not_run),
    ] {
        let (fix, scm, gate) = direct_gate().await;
        fix.store.set_project_checks("/tmp/repo", &checks).unwrap();
        let blocked = ci_passed(&fix, &scm, &gate).await;
        assert_eq!(
            blocked.status,
            PrGateStatus::AwaitingHumanApproval,
            "{checks:?}"
        );
        assert_eq!(blocked.status_detail.as_deref(), Some(detail));
        assert!(!blocked.auto_merge_armed);
        assert!(scm.ops().is_empty(), "{:?}", scm.ops());
    }
}

#[tokio::test]
async fn automatic_merge_needs_a_real_pass_on_the_exact_head() {
    for (other_head, passed, skipped) in [
        (true, true, false),
        (false, false, false),
        (false, true, true),
    ] {
        let (fix, scm, gate) = direct_gate().await;
        fix.store
            .set_project_checks("/tmp/repo", &[check("strict")])
            .unwrap();
        let sha = if other_head {
            &fix.base_sha
        } else {
            &gate.head_sha
        };
        record(&fix, &gate, sha, passed, skipped);
        let blocked = ci_passed(&fix, &scm, &gate).await;
        assert_eq!(blocked.status, PrGateStatus::AwaitingHumanApproval);
        assert!(scm.ops().is_empty(), "{:?}", scm.ops());
    }
}

#[tokio::test]
async fn automatic_merge_proceeds_without_a_gap() {
    for case in ["unconfigured", "passed", "not triggered"] {
        let (fix, scm, gate) = direct_gate().await;
        match case {
            "passed" => {
                fix.store
                    .set_project_checks("/tmp/repo", &[check("strict")])
                    .unwrap();
                record(&fix, &gate, &gate.head_sha, true, false);
            }
            "not triggered" => {
                fix.store
                    .set_project_checks("/tmp/repo", &[triggered_by("strict", "docs")])
                    .unwrap();
            }
            _ => {}
        }
        let merged = ci_passed(&fix, &scm, &gate).await;
        assert_eq!(merged.status, PrGateStatus::Merged, "{case}: {merged:?}");
        assert_eq!(scm.ops(), ["merge"], "{case}");
    }
}

/// The last look before the merge, for a list registered after the first one.
#[tokio::test]
async fn the_automatic_merge_itself_checks_the_list_again() {
    let (fix, scm, gate) = direct_gate().await;
    fix.store.set_project_checks("/tmp/repo", &[]).unwrap();
    let refused = merge_or_arm_approved_gate(
        &fix.store,
        scm.as_ref(),
        &gate.id,
        &gate.head_sha,
        ApprovalActor::HostAuto,
        None,
    )
    .await;
    assert!(matches!(refused, Err(Error::Policy)), "{refused:?}");
    assert!(scm.ops().is_empty(), "{:?}", scm.ops());
}

#[test]
fn unknown_candidate_paths_count_as_triggering_every_check() {
    let policy = ProjectCheckPolicy {
        repo_cwd: "/repo".into(),
        checks: vec![triggered_by("docs", "docs"), check("docs")],
        updated_at: String::new(),
    };
    let unrelated = ["src/a.rs".to_owned()];
    assert_eq!(
        select(&policy, Some(&unrelated), PLATFORM).commands().len(),
        1
    );
    // Both entries now apply, and their identical command runs once.
    let all = select(&policy, None, PLATFORM);
    assert_eq!(all.commands().len(), 1);
    let mut only_triggered = policy;
    only_triggered.checks.pop();
    assert!(select(&only_triggered, Some(&unrelated), PLATFORM)
        .commands()
        .is_empty());
    assert_eq!(select(&only_triggered, None, PLATFORM).commands().len(), 1);
}

#[test]
fn a_result_is_reused_only_when_its_command_text_is_unambiguous() {
    let command = |args: &[&str], cwd: Option<&str>| HostCheckCommand {
        program: "tool".into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        workdir_rel: cwd.map(str::to_owned),
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    assert!(may_reuse_result(&command(&["a", "b"], Some("ui"))));
    // Both display as `tool a b`.
    assert!(!may_reuse_result(&command(&["a b"], None)));
    assert!(!may_reuse_result(&command(&[""], None)));
    assert!(!may_reuse_result(&command(&[], Some("my ui"))));
}
