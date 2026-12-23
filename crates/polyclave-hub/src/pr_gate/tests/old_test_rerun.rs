//! Old-test evidence through the real gate, store and Git repositories.
use super::super::old_test_rerun::{unregistered_tests, RECORD};
use super::*;
use polyclave_core::old_test_rerun::{
    run_old_tests_against_candidate, OldTestCommand, OldTestRerunReport, OldTestRerunStatus,
};
use polyclave_store::{ProjectCheckEntry, ProjectCheckExecutor};
use std::sync::atomic::{AtomicUsize, Ordering};

const JOB: &str = "lead/old-tests";
const PRODUCT: &str = "src/product.txt";
const OLD_TEST: &str = "tests/check.txt";
const INLINE: &str = "src/inline.rs";
const FAILED: &str = "old-test rerun FAILED, baseline version of tests/check.txt";

/// Does nothing in a normal test run. In a combined tree it is the project's
/// test: `tests/check.txt` holds the product value that the test requires.
#[test]
fn fixture_child() {
    let Ok(check) = std::fs::read_to_string(OLD_TEST) else {
        return;
    };
    let product = std::fs::read_to_string(PRODUCT).unwrap();
    println!("product={product} check={check}");
    assert_eq!(product, check);
}

/// A registered check cannot name an absolute program, so [`Runner`] replaces
/// this name with [`fixture_command`].
const FIXTURE_PROGRAM: &str = "fixture-tests";

/// This test binary as a portable test command; see `fixture_child`.
fn fixture_command() -> OldTestCommand {
    let exe = std::env::current_exe().unwrap();
    let test = "pr_gate::tests::old_test_rerun::fixture_child";
    OldTestCommand {
        program: exe.to_str().unwrap().into(),
        args: ["--exact", test, "--nocapture"].map(Into::into).into(),
    }
}

/// Ordinary checks pass, as the candidate passes its own weakened test. The
/// rerun is the real one, without the OS sandbox of the production runner.
#[derive(Default)]
struct Runner {
    reruns: AtomicUsize,
    no_sandbox: bool,
}

impl HostCheckRunner for Runner {
    fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
        ci_aligned_host_checks()
    }
    fn sandbox_available(&self) -> bool {
        !self.no_sandbox
    }
    fn run_check<'a>(
        &'a self,
        _worktree_path: &'a Path,
        _base_sha: &'a str,
        _head_sha: &'a str,
        cmd: &'a HostCheckCommand,
    ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
        Box::pin(async move {
            Ok(HostCheckOutcome {
                command: cmd.display_command(),
                exit_status: 0,
                output: "ok".into(),
                passed: true,
            })
        })
    }
    fn run_old_tests<'a>(
        &'a self,
        mirror: &'a Path,
        base_sha: &'a str,
        head_sha: &'a str,
        cmd: &'a HostCheckCommand,
        _ctx: &'a HostCheckContext,
        timeout: Duration,
    ) -> BoxFuture<'a, std::result::Result<OldTestRerunReport, String>> {
        self.reruns.fetch_add(1, Ordering::SeqCst);
        assert!(!timeout.is_zero() && timeout <= Duration::from_secs(600));
        assert_eq!(cmd.program, FIXTURE_PROGRAM);
        let report = run_old_tests_against_candidate(
            mirror,
            base_sha,
            head_sha,
            &fixture_command(),
            timeout,
        )
        .map_err(|e| e.to_string());
        Box::pin(async move { report })
    }
}

struct Candidate {
    fix: JobScratchFixture,
    base: String,
    head: String,
}

/// `main` holds a product file, its standalone test and a file with an inline
/// test. The job branch adds one commit with `changes`.
fn job(changes: &[(&str, &str)]) -> Candidate {
    let fix = setup_job_branch_scratch_with(
        JOB,
        &[
            (PRODUCT, "strict"),
            (OLD_TEST, "strict"),
            (INLINE, "fn a() {}\n#[cfg(test)]\nmod tests {}\n"),
        ],
    );
    let base = fix.c2_sha.clone();
    git(&fix.repo, &["merge", "--ff-only", JOB]);
    git(&fix.repo, &["checkout", JOB]);
    for (path, content) in changes {
        std::fs::write(fix.repo.join(path), content).unwrap();
    }
    git(&fix.repo, &["add", "."]);
    git(
        &fix.repo,
        &["commit", "-m", "the requirement is relaxed now"],
    );
    let head = git(&fix.repo, &["rev-parse", "HEAD"]);
    git(&fix.repo, &["checkout", "main"]);
    git(
        &fix.repo,
        &[
            "push",
            fix.mirror.to_str().unwrap(),
            "refs/heads/*:refs/heads/*",
        ],
    );
    let (run_base, run_head) = (base.clone(), head.clone());
    fix.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET base_sha=?1, result_sha=?2 WHERE id='r00000002'",
                [&run_base, &run_head],
            )?;
            Ok(())
        })
        .unwrap();
    Candidate { fix, base, head }
}

fn entry(program: &str, args: &[&str], is_test: bool) -> ProjectCheckEntry {
    ProjectCheckEntry {
        id: "check".into(),
        name: "check".into(),
        program: program.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: String::new(),
        is_test,
        required_platforms: Vec::new(),
        trigger_paths: Vec::new(),
        executor: ProjectCheckExecutor::Host,
        confirmed: true,
        updated_at: String::new(),
    }
}

fn child(is_test: bool) -> ProjectCheckEntry {
    entry(FIXTURE_PROGRAM, &[], is_test)
}

impl Candidate {
    fn register(&self, check: ProjectCheckEntry) {
        self.fix
            .store
            .set_project_checks(self.fix.repo.to_str().unwrap(), &[check])
            .unwrap();
    }

    /// Refs, status and files of the checkout, and the refs of the mirror.
    fn state(&self) -> Vec<String> {
        let read = |path| std::fs::read_to_string(self.fix.repo.join(path)).unwrap();
        vec![
            git(&self.fix.repo, &["for-each-ref"]),
            git(&self.fix.repo, &["status", "--porcelain"]),
            git(&self.fix.repo, &["worktree", "list"]),
            git(&self.fix.mirror, &["for-each-ref"]),
            read(PRODUCT),
            read(OLD_TEST),
            read(INLINE),
        ]
    }

    fn request(&self) -> RunPrGateRequest {
        let mut req = job_branch_request(&self.fix, JOB, &self.head, ScmPolicy::LocalOnly);
        req.base_sha = self.base.clone();
        req.touched_paths = vec!["**".into()];
        // A changed test is high risk and needs two seats.
        req.reviewers.push(candidate::second_seat());
        req
    }

    /// The finished gate and the overview that the Reviewers got.
    async fn run(&self, runner: Option<Arc<dyn HostCheckRunner>>) -> (PrGateDto, String) {
        let reviewer = Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve; 2]),
            seen: Mutex::default(),
        });
        let deps = PrGateDeps {
            store: self.fix.store.clone(),
            scm: RacingScm::new(EnableAnswer::Armed),
            reviewer: reviewer.clone(),
            worker_revise: None,
            pusher: Arc::new(MockPusher {
                pushed: Mutex::default(),
            }),
            check_runner: runner,
        };
        let before = self.state();
        let gate = run_pr_gate(&deps, self.request()).await.unwrap();
        assert_eq!(self.state(), before, "the gate changed a repository");
        assert_eq!(gate.head_sha, self.head);
        let seen = reviewer.seen.lock().unwrap();
        assert!(!seen.is_empty(), "{gate:?}");
        // Every seat judges the same evidence.
        assert!(seen
            .iter()
            .all(|r| r.range_overview == seen[0].range_overview));
        (gate, seen[0].range_overview.clone())
    }
}

fn evidence(gate: &PrGateDto) -> &str {
    let records: Vec<_> = gate
        .host_checks
        .iter()
        .filter(|c| c.command == RECORD)
        .collect();
    let [record] = records[..] else {
        panic!("one evidence record expected: {gate:?}");
    };
    // Never shown as a passed check.
    assert!(record.skipped);
    assert_eq!(record.checked_sha, gate.head_sha);
    &record.output
}

#[tokio::test]
async fn a_weakened_test_is_caught_by_its_baseline_version() {
    let candidate = job(&[(PRODUCT, "weak"), (OLD_TEST, "weak")]);
    candidate.register(child(true));
    let runner = Arc::new(Runner::default());
    let (gate, overview) = candidate.run(Some(runner.clone())).await;

    // Evidence, not a verdict: a person can still approve a real change.
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.status_detail.as_deref(), Some(FAILED));
    check_job_branch_evidence(&gate, &candidate.head).unwrap();
    assert_eq!(runner.reruns.load(Ordering::SeqCst), 1);

    let text = evidence(&gate);
    for part in [
        FAILED,
        "- tests/check.txt",
        "the requirement is relaxed now",
        "product=weak check=strict",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!text.contains("manual review required"), "{text}");
    assert!(overview.contains(text), "{overview}");
    assert!(candidate
        .fix
        .store
        .hub_messages("hub")
        .unwrap()
        .iter()
        .any(|m| m.text.contains(FAILED)));
}

#[tokio::test]
async fn a_test_that_still_passes_in_its_old_version_needs_no_note() {
    let candidate = job(&[("src/one.rs", "fn other() {}\n"), (OLD_TEST, "strict ")]);
    candidate.register(child(true));
    let (gate, overview) = candidate.run(Some(Arc::new(Runner::default()))).await;
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.status_detail, None);
    let text = evidence(&gate);
    assert!(text.starts_with("old-test rerun passed"), "{text}");
    assert!(text.contains("does not prove"), "{text}");
    assert!(overview.contains(text));
}

#[tokio::test]
async fn inline_tests_are_flagged_and_never_reported_as_covered() {
    let inline = (
        INLINE,
        "fn a() {}\n#[cfg(test)]\nmod tests { fn weak() {} }\n",
    );
    let note = "manual review required, no rerun covers the tests in src/inline.rs";

    let only_inline = job(&[inline]);
    only_inline.register(child(true));
    let runner = Arc::new(Runner::default());
    let (gate, overview) = only_inline.run(Some(runner.clone())).await;
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.status_detail.as_deref(), Some(note));
    assert_eq!(runner.reruns.load(Ordering::SeqCst), 0);
    let text = evidence(&gate);
    assert!(!text.contains("passed"), "{text}");
    assert!(overview.contains(text));

    // A passing rerun of another file does not hide the inline one.
    let both = job(&[inline, (OLD_TEST, "strict ")]);
    both.register(child(true));
    let (gate, _) = both.run(Some(Arc::new(Runner::default()))).await;
    let detail = gate.status_detail.unwrap();
    assert!(detail.starts_with("old-test rerun passed"), "{detail}");
    assert!(detail.ends_with(note), "{detail}");
}

#[tokio::test]
async fn additive_changes_leave_the_gate_untouched() {
    let candidate = job(&[
        ("src/new.rs", "fn new() {}\n"),
        ("tests/new.txt", "new"),
        (PRODUCT, "stricter"),
    ]);
    candidate.register(child(true));
    let runner = Arc::new(Runner::default());
    let (gate, overview) = candidate.run(Some(runner.clone())).await;
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.status_detail, None);
    assert_eq!(runner.reruns.load(Ordering::SeqCst), 0);
    assert!(gate.host_checks.iter().all(|c| c.command != RECORD));
    assert!(!overview.contains("Old-test"), "{overview}");
}

#[tokio::test]
async fn a_rerun_that_cannot_happen_is_reported_as_not_run() {
    for (case, reason) in [
        ("no test", "no matching host check"),
        ("no sandbox", NO_SANDBOX_REASON),
        ("disabled", DISABLED_HOST_CHECKS_REASON),
    ] {
        let candidate = job(&[(PRODUCT, "weak"), (OLD_TEST, "weak")]);
        candidate.register(child(case != "no test"));
        if case == "disabled" {
            candidate
                .fix
                .store
                .set_job_branch_host_checks_enabled(candidate.fix.repo.to_str().unwrap(), false)
                .unwrap();
        }
        let runner = Arc::new(Runner {
            no_sandbox: case == "no sandbox",
            ..Runner::default()
        });
        let (gate, overview) = candidate.run(Some(runner.clone())).await;
        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{case}");
        assert_eq!(runner.reruns.load(Ordering::SeqCst), 0, "{case}");
        let text = evidence(&gate);
        assert!(
            text.starts_with(&format!("old-test rerun NOT RUN ({reason}")),
            "{case}: {text}"
        );
        assert!(text.contains("- tests/check.txt"), "{case}: {text}");
        assert!(overview.contains(text), "{case}");
        let detail = gate.status_detail.unwrap();
        assert!(
            detail.contains("old-test rerun NOT RUN"),
            "{case}: {detail}"
        );
    }
}

#[test]
fn a_timeout_before_the_start_is_a_report_and_not_an_error() {
    let candidate = job(&[(PRODUCT, "weak"), (OLD_TEST, "weak")]);
    let (mirror, base, head) = (&candidate.fix.mirror, &candidate.base, &candidate.head);
    let report =
        run_old_tests_against_candidate(mirror, base, head, &fixture_command(), Duration::ZERO)
            .unwrap();
    assert_eq!(report.status, OldTestRerunStatus::TimedOut);
    assert_eq!(report.output_tail, "");
    assert_eq!(report.overlaid_files, [OLD_TEST]);
}

#[test]
fn unregistered_lists_rerun_only_their_own_test_commands() {
    let command = |program: &str, args: &[&str]| HostCheckCommand {
        program: program.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    assert!(unregistered_tests(&ci_aligned_host_checks()).is_empty());
    let tests = [
        command("cargo", &["test", "--offline"]),
        command("npm", &["run", "test:unit"]),
        command("pytest", &[]),
    ];
    let mut all = tests.to_vec();
    all.push(command("cargo", &["fmt", "--check"]));
    all.push(command("sh", &["-c", "test -f a"]));
    assert_eq!(unregistered_tests(&all), tests);
}

/// No injected runner, as in the daemon: the rerun is in the OS sandbox.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_production_runner_reruns_old_tests_in_the_sandbox() {
    let candidate = job(&[(PRODUCT, "weak"), (OLD_TEST, "weak")]);
    // The write outside of the tree must not work.
    let escape = candidate.fix.repo.join("escaped");
    let script = format!(
        "touch '{}' 2>/dev/null; echo \"check=$(cat {OLD_TEST})\"; cmp {PRODUCT} {OLD_TEST}",
        escape.display()
    );
    candidate.register(entry("sh", &["-c", &script], true));
    let (gate, _) = candidate.run(None).await;
    assert!(!escape.exists());
    let text = evidence(&gate);
    if !host_check_sandbox_available() {
        // For example inside a Worker's own sandbox: nothing may run at all.
        let reason = format!("old-test rerun NOT RUN ({NO_SANDBOX_REASON})");
        assert!(text.starts_with(&reason), "{text}");
        return;
    }
    assert!(text.starts_with(FAILED), "{text}");
    assert!(text.contains("check=strict"), "{text}");
    assert_eq!(gate.status_detail.as_deref(), Some(FAILED), "{gate:?}");
}
