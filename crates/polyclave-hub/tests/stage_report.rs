//! M14 stage report and D28 §7 code health candidates, from synthetic facts.

use polyclave_hub::stage_report::*;

fn sha(n: u32) -> String {
    format!("{n:040x}")
}

const START: u32 = 1;
const END: u32 = 2;

fn ticket(id: &str, evidence: EvidenceClass) -> TicketFact {
    TicketFact {
        ticket_id: id.into(),
        sequence: 1,
        title: format!("Title of {id}"),
        kind: TicketKind::Feature,
        evidence,
        delivered_sha: Some(sha(END)),
        commits: vec![sha(100)],
    }
}

fn run(id: &str, vendor: &str, model: &str, cost: Option<u64>) -> RunFact {
    RunFact {
        run_id: id.into(),
        sequence: 1,
        ticket_id: Some("t-real".into()),
        vendor: vendor.into(),
        model: model.into(),
        account: RunAccount::Worker,
        is_rework: false,
        outcome: RunOutcome::Completed,
        duration_ms: Some(1_500),
        cost_usd_micros: cost,
    }
}

fn tests(id: &str, platform: Platform, passed: u64) -> TestRunFact {
    TestRunFact {
        event_id: id.into(),
        sequence: 1,
        kind: TestKind::Rust,
        platform,
        suite: "workspace".into(),
        tested_sha: sha(END),
        counts: Some(TestCounts {
            passed,
            failed: 0,
            ignored: 1,
        }),
    }
}

fn ci(id: &str, sequence: u64, platform: Platform, conclusion: CiConclusion) -> CiJobFact {
    CiJobFact {
        event_id: id.into(),
        sequence,
        job: "rust".into(),
        platform,
        sha: sha(END),
        conclusion,
    }
}

fn candidate(id: &str, category: HealthCategory) -> CodeHealthCandidate {
    CodeHealthCandidate {
        candidate_id: id.into(),
        sequence: 1,
        category,
        evidence: "two copies of the parser".into(),
        impact: "fixes land in one copy only".into(),
        suggestion: "share one parser".into(),
        recovery_cost: "one small revert".into(),
        next_review_trigger: "next parser change".into(),
        source_commits: vec![sha(100)],
        lines: None,
        churn: None,
    }
}

/// A stage with nothing missing.
fn complete_input() -> StageReportInput {
    let required = [Platform::Macos, Platform::Windows];
    StageReportInput {
        stage: StageIdentity {
            stage_id: "stage-2".into(),
            start_sha: sha(START),
            end_sha: sha(END),
            branch_or_main: "main".into(),
            status: StageStatus::AwaitingUser,
        },
        tickets: vec![ticket("t-real", EvidenceClass::Real)],
        runs: vec![run("r1", "claude", "opus", Some(1_250_000))],
        required_tests: required
            .map(|platform| RequiredTest {
                kind: TestKind::Rust,
                platform,
            })
            .to_vec(),
        tests: vec![
            tests("e1", Platform::Macos, 10),
            tests("e2", Platform::Windows, 9),
        ],
        required_ci_platforms: required.to_vec(),
        ci_jobs: vec![
            ci("c1", 1, Platform::Macos, CiConclusion::Success),
            ci("c2", 2, Platform::Windows, CiConclusion::Success),
        ],
        reviews: vec![StageReviewFact {
            review_id: "review-1".into(),
            sequence: 1,
            reviewed_sha: sha(END),
            verdict: ReviewVerdict::ApproveWithNits,
            open_p0: 0,
            open_p1: 0,
            open_p2: 2,
            open_p3: 1,
            evidence_gaps: vec![],
        }],
        retrospective: Some(RetrospectiveOutcome {
            promoted: 1,
            candidates: 2,
            conflicts: 0,
            check_suggestions: 3,
        }),
        obligations: vec![],
        health_candidates: vec![candidate("h1", HealthCategory::SafeCleanup)],
        prior_cleanup_commits: vec![],
    }
}

fn build(input: &StageReportInput) -> StageReport {
    build_stage_report(input).expect("valid input")
}

fn ids(tickets: &[TicketLine]) -> Vec<&str> {
    tickets.iter().map(|t| t.ticket_id.as_str()).collect()
}

#[test]
fn a_complete_stage_has_no_gaps() {
    let report = build(&complete_input());
    assert_eq!(report.evidence_gaps, vec![]);
    assert_eq!(report.carryover, vec![]);
    let markdown = render_stage_report_markdown(&report);
    assert!(markdown.contains("### Evidence gaps\n\nNone.\n"));
    assert!(markdown.contains("Review: APPROVE WITH NITS"));
    assert!(markdown.contains("open P0 0, P1 0, P2 2, P3 1"));
    assert!(markdown.contains("1 promoted, 2 candidates, 0 conflicts, 3 check suggestions"));
    assert!(markdown.contains("$1.250000"));
}

#[test]
fn replayed_and_reordered_facts_change_nothing() {
    let mut input = complete_input();
    let mut rework = run("r2", "claude", "opus", Some(5));
    rework.is_rework = true;
    input.runs.push(rework);
    input
        .tickets
        .push(ticket("t-fixture", EvidenceClass::Fixture));
    input.ci_jobs.push(ci(
        "c0",
        0,
        Platform::Macos,
        CiConclusion::Failure {
            category: CiFailureCategory::Lint,
        },
    ));
    let once = build(&input);

    let mut replayed = input.clone();
    replayed.tickets.extend(input.tickets.clone());
    replayed.runs.extend(input.runs.clone());
    replayed.tests.extend(input.tests.clone());
    replayed.ci_jobs.extend(input.ci_jobs.clone());
    replayed.reviews.extend(input.reviews.clone());
    replayed
        .health_candidates
        .extend(input.health_candidates.clone());
    replayed.tickets.reverse();
    replayed.runs.reverse();
    replayed.tests.reverse();
    replayed.ci_jobs.reverse();

    assert_eq!(build(&replayed), once);
    assert_eq!(once.usage.by_model[0].runs, 2);
    assert_eq!(once.usage.by_model[0].reworks, 1);
    assert_eq!(once.quality.rework_runs, 1);
    assert_eq!(once.quality.ci_failures[&CiFailureCategory::Lint], 1);
    // The later green rerun of the same job closes the gap.
    assert_eq!(once.evidence_gaps, vec![]);
}

#[test]
fn a_later_fact_supersedes_and_a_contradiction_is_reported() {
    let mut input = complete_input();
    let mut later = run("r1", "claude", "opus", Some(7));
    later.sequence = 2;
    later.outcome = RunOutcome::Failed;
    input.runs.insert(0, later);
    let report = build(&input);
    assert_eq!(report.usage.by_model[0].runs, 1);
    assert_eq!(report.usage.by_model[0].failures, 1);
    assert_eq!(report.evidence_gaps, vec![]);

    // Same ID and position, different content: never keep the better claim.
    let conflict = EvidenceGap::ConflictingFacts {
        fact: "ticket".into(),
        id: "t-real".into(),
    };
    for position in [0, 1] {
        let mut input = complete_input();
        input
            .tickets
            .insert(position, ticket("t-real", EvidenceClass::Fixture));
        let report = build(&input);
        assert!(report.tickets.real.is_empty());
        assert_eq!(ids(&report.tickets.fixture), ["t-real"]);
        assert_eq!(report.evidence_gaps, vec![conflict.clone()]);
    }
}

#[test]
fn evidence_classes_stay_separate() {
    let mut input = complete_input();
    let mut claimed = ticket("t-claimed", EvidenceClass::Real);
    claimed.delivered_sha = None;
    input.tickets.extend([
        ticket("t-fixture", EvidenceClass::Fixture),
        ticket("t-partial", EvidenceClass::Partial),
        ticket("t-unverified", EvidenceClass::Unverified),
        claimed,
    ]);
    let report = build(&input);
    assert_eq!(ids(&report.tickets.real), ["t-real"]);
    assert_eq!(ids(&report.tickets.fixture), ["t-fixture"]);
    assert_eq!(ids(&report.tickets.partial), ["t-partial"]);
    assert_eq!(
        ids(&report.tickets.unverified),
        ["t-claimed", "t-unverified"]
    );
    assert_eq!(
        report.evidence_gaps,
        vec![EvidenceGap::RealClaimWithoutDelivery {
            ticket_id: "t-claimed".into()
        }]
    );
    let carried: Vec<&str> = report.carryover.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        carried,
        [
            "ticket:t-claimed",
            "ticket:t-fixture",
            "ticket:t-partial",
            "ticket:t-unverified"
        ]
    );

    let markdown = render_stage_report_markdown(&report);
    assert!(markdown.contains("**Real: 1**\n\n- t-real:"));
    assert!(markdown.contains("**Partial: 1**\n\n- t-partial:"));
    assert!(markdown.contains("**Fixture (not real delivery): 1**\n\n- t-fixture:"));
    assert!(markdown.contains("**Unverified: 2**\n\n- t-claimed:"));
}

#[test]
fn obligations_are_carried_until_real_evidence_closes_them() {
    let obligation = |id: &str, evidence| ObligationFact {
        obligation_id: id.into(),
        sequence: 1,
        description: "five real tickets".into(),
        evidence,
    };
    let mut input = complete_input();
    input.obligations = vec![
        obligation("closed", EvidenceClass::Real),
        obligation("drill", EvidenceClass::Fixture),
        obligation("open", EvidenceClass::Unverified),
    ];
    let report = build(&input);
    let carried: Vec<&str> = report.carryover.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(carried, ["drill", "open"]);
    let markdown = render_stage_report_markdown(&report);
    assert!(markdown.contains("- drill (fixture): five real tickets"));
    assert!(markdown.contains("- open (unverified): five real tickets"));
}

#[test]
fn unknown_cost_and_duration_are_never_zero() {
    let mut input = complete_input();
    let mut unmeasured = run("r2", "agy", "neon", None);
    unmeasured.duration_ms = None;
    input.runs.push(unmeasured);
    input.runs.push(run("r3", "claude", "opus", None));
    let report = build(&input);

    let row = |vendor: &str| {
        report
            .usage
            .by_model
            .iter()
            .find(|row| row.vendor == vendor)
            .unwrap()
    };
    assert_eq!(row("agy").cost_usd_micros.total, None);
    assert_eq!(row("agy").cost_usd_micros.known_subtotal, None);
    assert_eq!(row("agy").duration_ms.total, None);
    // One unknown Run makes the total unknown; the known part stays visible.
    assert_eq!(row("claude").cost_usd_micros.total, None);
    assert_eq!(
        row("claude").cost_usd_micros.known_subtotal,
        Some(1_250_000)
    );
    assert_eq!(row("claude").duration_ms.total, Some(3_000));

    let markdown = render_stage_report_markdown(&report);
    assert!(markdown.contains("| agy | neon | 1 | 0 | 0 | 0 | unknown | unknown |"));
    assert!(markdown.contains("3.000 s | unknown (known part $1.250000, 1 unknown) |"));
    assert!(!markdown.contains("$0"));
    let json = serde_json::to_value(&report).unwrap();
    assert!(json["usage"]["by_model"][0]["cost_usd_micros"]["total"].is_null());
}

#[test]
fn candidates_are_capped_at_ten_in_a_stable_order() {
    let mut input = complete_input();
    input.health_candidates = (0..12)
        .map(|n| candidate(&format!("h{n:02}"), HealthCategory::Observe))
        .collect();
    // Line counts must not move a candidate up or down.
    input.health_candidates[11].lines = Some(50_000);
    input.health_candidates[11].churn = Some(900);
    input
        .health_candidates
        .push(candidate("z-urgent", HealthCategory::FixNow));
    let report = build(&input);
    let listed: Vec<&str> = report
        .code_health
        .candidates
        .iter()
        .map(|c| c.candidate_id.as_str())
        .collect();
    assert_eq!(
        listed,
        ["z-urgent", "h00", "h01", "h02", "h03", "h04", "h05", "h06", "h07", "h08"]
    );
    assert_eq!(report.code_health.omitted, 3);

    input.health_candidates.reverse();
    assert_eq!(build(&input), report);

    let markdown = render_stage_report_markdown(&report);
    assert!(markdown.contains("\n10. **Observe** h08"));
    assert!(!markdown.contains("\n11. "));
    assert!(markdown.contains("Not listed: 3 over the limit of 10, 0 refused."));
}

#[test]
fn every_category_is_rendered_and_lines_are_informational() {
    let mut input = complete_input();
    input.health_candidates = vec![
        candidate("a", HealthCategory::Observe),
        candidate("b", HealthCategory::UserArchitectureDiscussion),
        candidate("c", HealthCategory::WithFeature),
        candidate("d", HealthCategory::SafeCleanup),
        candidate("e", HealthCategory::FixNow),
    ];
    input.health_candidates[4].lines = Some(9_000);
    let markdown = render_stage_report_markdown(&build(&input));
    for line in [
        "1. **Fix now** e:",
        "2. **Safe cleanup** d:",
        "3. **With feature** c:",
        "4. **User architecture discussion** b:",
        "5. **Observe** a:",
        "(for information: lines 9000)",
    ] {
        assert!(markdown.contains(line), "missing {line}");
    }
}

#[test]
fn candidates_need_every_field_and_cannot_carry_a_score() {
    type Blank = fn(&mut CodeHealthCandidate);
    let blanks: [(&str, Blank); 6] = [
        ("evidence", |c| c.evidence = " ".into()),
        ("impact", |c| c.impact.clear()),
        ("suggestion", |c| c.suggestion.clear()),
        ("recovery_cost", |c| c.recovery_cost.clear()),
        ("next_review_trigger", |c| c.next_review_trigger.clear()),
        ("source_commits", |c| c.source_commits.clear()),
    ];
    for (field, blank) in blanks {
        let mut input = complete_input();
        blank(&mut input.health_candidates[0]);
        let health = build(&input).code_health;
        assert!(health.candidates.is_empty(), "{field}");
        assert_eq!(
            health.refused[0].refusal,
            CandidateRefusal::MissingField {
                field: field.into()
            }
        );
    }

    let mut json = serde_json::to_value(candidate("h", HealthCategory::Observe)).unwrap();
    assert!(serde_json::from_value::<CodeHealthCandidate>(json.clone()).is_ok());
    json["health_score"] = 87.into();
    assert!(serde_json::from_value::<CodeHealthCandidate>(json).is_err());
}

#[test]
fn cleanup_commits_do_not_propose_more_cleanup() {
    let mut input = complete_input();
    let mut cleanup = ticket("t-cleanup", EvidenceClass::Real);
    cleanup.kind = TicketKind::Cleanup;
    cleanup.commits = vec![sha(200)];
    cleanup.delivered_sha = Some(sha(202));
    input.tickets.push(cleanup);
    input.prior_cleanup_commits = vec![sha(201)];

    let from = |id: &str, commits: &[u32]| {
        let mut c = candidate(id, HealthCategory::SafeCleanup);
        c.source_commits = commits.iter().copied().map(sha).collect();
        c
    };
    let mut abbreviated = from("abbreviated", &[200]);
    abbreviated.source_commits[0].truncate(12);
    input.health_candidates = vec![
        from("this-stage", &[200]),
        from("earlier-stage", &[200, 201]),
        from("landed-as-new-sha", &[202]),
        // Feature work is also a cause, so the finding stands by itself.
        from("mixed", &[100, 200]),
        abbreviated,
    ];
    let health = build(&input).code_health;
    assert_eq!(health.candidates.len(), 1);
    assert_eq!(health.candidates[0].candidate_id, "mixed");
    let refused: Vec<_> = health
        .refused
        .iter()
        .map(|r| (r.candidate_id.as_str(), r.refusal.clone()))
        .collect();
    assert_eq!(
        refused,
        [
            ("abbreviated", CandidateRefusal::InvalidSourceCommit),
            ("earlier-stage", CandidateRefusal::CleanupCommitOnly),
            ("landed-as-new-sha", CandidateRefusal::CleanupCommitOnly),
            ("this-stage", CandidateRefusal::CleanupCommitOnly),
        ]
    );

    input.prior_cleanup_commits = vec!["abc123".into()];
    assert!(build_stage_report(&input).is_err());
}

#[test]
fn cleanup_allowance_counts_worker_runs_on_cleanup_tickets() {
    let mut input = complete_input();
    let allowance = build(&input).code_health.allowance;
    assert_eq!(
        (allowance.max_cleanup_tickets, allowance.max_cleanup_runs),
        (1, 3)
    );
    assert_eq!((allowance.used_tickets, allowance.used_runs), (0, 0));
    assert!(allowance.may_open_ticket());

    let mut cleanup = ticket("t-cleanup", EvidenceClass::Real);
    cleanup.kind = TicketKind::Cleanup;
    input.tickets.push(cleanup);
    let mut add = |id: &str, account| {
        let mut r = run(id, "claude", "opus", None);
        r.ticket_id = Some("t-cleanup".into());
        r.account = account;
        input.runs.push(r);
        build(&input)
    };
    // The review of a cleanup ticket belongs to the review account.
    add("review", RunAccount::Review);
    add("w1", RunAccount::Worker);
    let allowance = add("w2", RunAccount::Cleanup).code_health.allowance;
    assert_eq!((allowance.used_tickets, allowance.used_runs), (1, 2));
    assert!(!allowance.may_open_ticket());
    assert!(allowance.may_start_run());

    let allowance = add("w3", RunAccount::Cleanup).code_health.allowance;
    assert!(!allowance.may_start_run());
    assert!(!allowance.is_exceeded());

    let report = add("w4", RunAccount::Cleanup);
    assert!(report.code_health.allowance.is_exceeded());
    assert!(render_stage_report_markdown(&report).contains("4 of 3 Runs (exceeded)"));
}

#[test]
fn missing_platforms_and_zero_tests_are_explicit() {
    let mut input = complete_input();
    input.tests = vec![tests("e1", Platform::Macos, 0)];
    let mut unparsed = tests("e3", Platform::Macos, 0);
    unparsed.kind = TestKind::Browser;
    unparsed.suite = "browser".into();
    unparsed.counts = None;
    input.tests.push(unparsed);
    input.ci_jobs.pop();
    let report = build(&input);
    assert_eq!(
        report.evidence_gaps,
        vec![
            EvidenceGap::MissingPlatformTests {
                kind: TestKind::Rust,
                platform: Platform::Windows
            },
            EvidenceGap::ZeroTests {
                kind: TestKind::Rust,
                platform: Platform::Macos,
                suite: "workspace".into()
            },
            EvidenceGap::UnknownTestCounts {
                kind: TestKind::Browser,
                platform: Platform::Macos,
                suite: "browser".into()
            },
            EvidenceGap::MissingCi {
                platform: Platform::Windows
            },
        ]
    );
    let markdown = render_stage_report_markdown(&report);
    assert!(markdown.contains("Missing platform: no Rust test result for Windows"));
    assert!(markdown.contains("Zero tests: Rust suite workspace ran no tests on macOS"));
    assert!(markdown.contains("Missing platform: no Windows CI for the end commit"));
    assert!(markdown.contains("| browser | macOS | 1 | unknown | unknown | unknown |"));
}

#[test]
fn evidence_for_another_commit_does_not_prove_the_stage() {
    let mut input = complete_input();
    input.tests[1].tested_sha = sha(50);
    input.ci_jobs[1].sha = sha(50);
    input.reviews[0].reviewed_sha = sha(50);
    input.reviews[0].open_p1 = 1;
    let gaps = build(&input).evidence_gaps;
    assert_eq!(
        gaps,
        vec![
            EvidenceGap::StaleTests {
                kind: TestKind::Rust,
                platform: Platform::Windows,
                suite: "workspace".into(),
                tested_sha: sha(50)
            },
            EvidenceGap::MissingCi {
                platform: Platform::Windows
            },
            EvidenceGap::StageReviewStale {
                reviewed_sha: sha(50)
            },
            EvidenceGap::ApprovedWithBlockingFindings,
        ]
    );
}

#[test]
fn undeclared_requirements_and_absent_outcomes_are_gaps() {
    let mut input = complete_input();
    input.required_tests.clear();
    input.required_ci_platforms.clear();
    input.reviews.clear();
    input.retrospective = None;
    let report = build(&input);
    assert_eq!(
        report.evidence_gaps,
        vec![
            EvidenceGap::TestRequirementsNotDeclared,
            EvidenceGap::CiRequirementsNotDeclared,
            EvidenceGap::StageReviewMissing,
            EvidenceGap::RetrospectiveMissing,
        ]
    );
    let markdown = render_stage_report_markdown(&report);
    assert!(markdown.contains("- Review: not recorded"));
    assert!(markdown.contains("- Retrospective: not recorded"));
}

#[test]
fn a_rerun_replaces_the_suite_result_instead_of_adding_to_it() {
    let mut input = complete_input();
    let mut rerun = tests("e9", Platform::Macos, 12);
    rerun.sequence = 9;
    input.tests.insert(0, rerun);
    let quality = build(&input).quality;
    assert_eq!(quality.tests_by_platform[0].passed.total, Some(12));
    assert_eq!(quality.tests_by_kind[0].passed.total, Some(21));
}

#[test]
fn json_round_trips_and_markdown_is_deterministic() {
    let mut input = complete_input();
    input.ci_jobs.push(ci(
        "c3",
        3,
        Platform::Windows,
        CiConclusion::Failure {
            category: CiFailureCategory::Test,
        },
    ));
    input.tickets.push(ticket("t-fix", EvidenceClass::Fixture));
    input.runs.push(run("r2", "agy", "neon", None));
    input.health_candidates[0].evidence.clear();

    let input_json = serde_json::to_string(&input).unwrap();
    let read: StageReportInput = serde_json::from_str(&input_json).unwrap();
    assert_eq!(read, input);

    let report = build(&input);
    let json = serde_json::to_string(&report).unwrap();
    let read: StageReport = serde_json::from_str(&json).unwrap();
    assert_eq!(read, report);
    assert_eq!(serde_json::to_string(&read).unwrap(), json);
    let markdown = render_stage_report_markdown(&report);
    assert_eq!(render_stage_report_markdown(&read), markdown);
    assert_eq!(render_stage_report_markdown(&build(&input)), markdown);
    assert!(markdown.contains("CI failures: test 1"));
}

#[test]
fn recorded_text_cannot_change_the_report_structure() {
    let mut input = complete_input();
    input.tickets[0].title = "ok\n\n**Real: 99** | <b> [x](y)".into();
    input.runs[0].model = "a|b".into();
    let markdown = render_stage_report_markdown(&build(&input));
    assert!(markdown.contains("- t-real: ok \\*\\*Real: 99\\*\\* \\| \\<b\\> \\[x\\](y) @"));
    assert!(markdown.contains("| claude | a\\|b | 1 |"));
}

#[test]
fn an_unidentified_stage_is_refused() {
    let mut input = complete_input();
    input.stage.end_sha = "HEAD".into();
    assert!(build_stage_report(&input).is_err());
    let mut input = complete_input();
    input.stage.stage_id = " ".into();
    assert!(build_stage_report(&input).is_err());
}
