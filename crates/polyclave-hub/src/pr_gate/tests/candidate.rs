use super::*;

pub(super) fn second_seat() -> ReviewerSpec {
    ReviewerSpec {
        vendor: Vendor::Agy,
        model: "default".into(),
        reasoning_effort: None,
    }
}

#[tokio::test]
async fn only_final_approved_head_is_published_with_all_required_seats() {
    for (path, seats) in [("src/plain.txt", 1), ("src/auth.rs", 2)] {
        let fix = setup_git_and_store();
        let revised = extend_good_head(&fix, path, "revision");
        let scm = RacingScm::new(EnableAnswer::Armed);
        scm.set_head(&revised);
        let pusher = Arc::new(MockPusher {
            pushed: Mutex::new(vec![]),
        });
        let reviewer = Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![
                ReviewVerdict::Revise,
                ReviewVerdict::Approve,
                ReviewVerdict::Approve,
            ]),
            seen: Mutex::new(vec![]),
        });
        let mut deps = arming_deps(&fix, scm.clone()).await;
        deps.reviewer = reviewer.clone();
        deps.pusher = pusher.clone();
        deps.worker_revise = Some(Arc::new(MockRevise {
            next_sha: revised.clone(),
            bounces: AtomicUsize::new(0),
        }));
        let mut req = range_request(&fix, &fix.good_head_sha, "feat/revised");
        req.reviewers.push(second_seat());
        let gate = run_pr_gate(&deps, req).await.unwrap();
        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
        assert_eq!(
            *pusher.pushed.lock().unwrap(),
            vec![(revised.clone(), "feat/revised".into())]
        );
        let seen = reviewer.seen.lock().unwrap();
        assert_eq!(seen.len(), 1 + seats);
        assert_eq!(seen[0].head_sha, fix.good_head_sha);
        assert!(seen[1..].iter().all(|r| r.head_sha == revised
            && r.base_sha == fix.base_sha
            && r.chunk_text.contains(path)));
        assert_eq!(gate.reviews.len(), 1 + seats);
        assert!(gate.reviews[0].github_review_id.is_none());
        assert!(gate.reviews[1..]
            .iter()
            .all(|r| r.reviewed_sha == revised && r.github_review_id.is_some()));
        let remote = scm.state.reviews.lock().unwrap();
        assert_eq!(remote.len(), seats);
        assert!(remote
            .iter()
            .all(|r| r.reviewed_sha == revised && r.event == ReviewEvent::Approve));
    }
}

#[tokio::test]
async fn revision_without_required_seats_and_rejection_never_publish() {
    for revise in [false, true] {
        let fix = setup_git_and_store();
        let scm = RacingScm::new(EnableAnswer::Armed);
        let pusher = Arc::new(MockPusher {
            pushed: Mutex::new(vec![]),
        });
        let mut deps = arming_deps(&fix, scm.clone()).await;
        let reviewer = Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Revise, ReviewVerdict::Approve]),
            seen: Mutex::new(vec![]),
        });
        deps.reviewer = reviewer.clone();
        deps.pusher = pusher.clone();
        if revise {
            deps.worker_revise = Some(Arc::new(MockRevise {
                next_sha: extend_good_head(&fix, "src/credential.rs", "revision"),
                bounces: AtomicUsize::new(0),
            }));
        }
        let req = range_request(&fix, &fix.good_head_sha, "feat/withheld");
        let gate = run_pr_gate(&deps, req).await.unwrap();
        assert_eq!(
            gate.status,
            if revise {
                PrGateStatus::Escalated
            } else {
                PrGateStatus::ReviseRequested
            }
        );
        assert!(gate.pr_number.is_none());
        assert!(pusher.pushed.lock().unwrap().is_empty());
        assert!(scm.state.reviews.lock().unwrap().is_empty());
        assert_eq!(reviewer.seen.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn pause_during_review_stops_publication() {
    struct Pausing(Store);
    impl ReviewerExecutor for Pausing {
        fn check_available(&self, _: &ReviewerSpec) -> Result<()> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            _: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome>> {
            self.0.set_pause(true, None).unwrap();
            Box::pin(async {
                Ok(ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: COMPLETE_REVIEW_REPORT.into(),
                })
            })
        }
    }
    let fix = setup_git_and_store();
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(vec![]),
    });
    let scm = RacingScm::new(EnableAnswer::Armed);
    let mut deps = arming_deps(&fix, scm.clone()).await;
    deps.pusher = pusher.clone();
    deps.reviewer = Arc::new(Pausing(fix.store.clone()));
    let req = range_request(&fix, &fix.good_head_sha, "feat/paused");
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::Paused);
    assert!(gate.pr_number.is_none());
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(scm.state.reviews.lock().unwrap().is_empty());
}

#[tokio::test]
async fn job_revision_recomputes_risk_before_host_checks() {
    let branch = "lead/revise-risk";
    let fix = setup_job_branch_scratch(branch);
    git(&fix.repo, &["checkout", "-b", "fix", &fix.c2_sha]);
    std::fs::write(fix.repo.join("src/token.rs"), "revision").unwrap();
    git(&fix.repo, &["add", "src/token.rs"]);
    git(&fix.repo, &["commit", "-m", "fix"]);
    let revised = git(&fix.repo, &["rev-parse", "HEAD"]);
    git(
        &fix.mirror,
        &["fetch", fix.repo.to_str().unwrap(), &revised],
    );
    git(&fix.repo, &["checkout", "main"]);
    let reviewer = Arc::new(CapturingJobReviewer {
        verdicts: Mutex::new(vec![
            ReviewVerdict::Revise,
            ReviewVerdict::Approve,
            ReviewVerdict::Approve,
        ]),
        seen: Mutex::new(vec![]),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: reviewer.clone(),
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: revised.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(vec![]),
        }),
        check_runner: None,
    };
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), false)
        .unwrap();
    let mut req = job_branch_request(&fix, branch, &fix.c2_sha, ScmPolicy::LocalOnly);
    req.reviewers.push(second_seat());
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    let seen = reviewer.seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[1..]
        .iter()
        .all(|r| r.head_sha == revised && r.chunk_text.contains("src/token.rs")));
    assert_ne!(seen[1].vendor, seen[2].vendor);
}

#[tokio::test]
async fn incremental_recheck_requires_exact_scope_proof_and_a_fresh_verdict() {
    struct SpellingReview {
        seen: Mutex<Vec<ReviewWorktreeRequest>>,
        finding: &'static str,
    }
    impl ReviewerExecutor for SpellingReview {
        fn check_available(&self, _: &ReviewerSpec) -> Result<()> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome>> {
            let mut seen = self.seen.lock().unwrap();
            seen.push(req);
            let outcome = if seen.len() == 1 {
                ReviewOutcome {
                    verdict: ReviewVerdict::Revise,
                    comments: COMPLETE_REVIEW_REPORT.replace(
                        "VERDICT: APPROVE",
                        &format!("{}\nVERDICT: REQUEST CHANGES", self.finding),
                    ),
                }
            } else {
                ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: COMPLETE_REVIEW_REPORT.into(),
                }
            };
            Box::pin(async move { Ok(outcome) })
        }
    }
    for (finding, replacement, delta) in [
        ("Only typo: docs/label.txt:1", "Settings\n", true),
        ("Only typo: docs/other.txt:1", "Settings\n", false),
        (
            "Only typo: docs/label.txt:1",
            "Change the entire behavior\n",
            false,
        ),
    ] {
        let fix = setup_git_and_store();
        let work = fix._dir.path().join("work");
        std::fs::create_dir_all(work.join("docs")).unwrap();
        git(&work, &["branch", "target", &fix.base_sha]);
        let first = extend_good_head(&fix, "docs/label.txt", "Setings\n");
        let final_head = extend_good_head(&fix, "docs/label.txt", replacement);
        let repo = work.to_str().unwrap().to_owned();
        fix.store.write(move |db| {
            db.execute("UPDATE tickets SET repo_cwd=?1, mandate_json='{\"allowed_paths\":[\"src/**\",\"docs/**\"],\"goal\":\"Update displayed text\"}' WHERE id='t1'",[repo])?;
            Ok(())
        }).unwrap();
        let reviewer = Arc::new(SpellingReview {
            seen: Mutex::new(vec![]),
            finding,
        });
        let mut deps = arming_deps(&fix, RacingScm::new(EnableAnswer::Armed)).await;
        deps.reviewer = reviewer.clone();
        deps.worker_revise = Some(Arc::new(MockRevise {
            next_sha: final_head.clone(),
            bounces: AtomicUsize::new(0),
        }));
        let mut req = range_request(&fix, &first, "feat/spelling");
        req.touched_paths.push("docs/**".into());
        req.scm_policy = ScmPolicy::LocalOnly;
        req.base_branch = "target".into();
        let gate = run_pr_gate(&deps, req).await.unwrap();
        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
        let seen = reviewer.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].chunk_files.contains(&"src/lib.rs".to_owned()));
        assert_eq!(
            seen[1].chunk_files.contains(&"src/lib.rs".to_owned()),
            !delta
        );
        assert_eq!(
            seen[1]
                .range_overview
                .contains("Independent incremental review"),
            delta
        );
        assert_eq!(seen[1].head_sha, final_head);
        assert_eq!(gate.reviews.len(), 2);
        assert_eq!(gate.reviews[0].verdict, ReviewVerdict::Revise);
        assert_eq!(gate.reviews[1].verdict, ReviewVerdict::Approve);
        let receipt = gate.reviews[1].coverage.as_ref().unwrap();
        assert_eq!(receipt.base_sha, if delta { first } else { fix.base_sha });
        assert_eq!(receipt.head_sha, final_head);
    }
}

#[tokio::test]
async fn missing_coverage_cannot_resume_checks_as_an_approval() {
    let branch = "lead/unproven";
    let fix = setup_job_branch_scratch(branch);
    let req = job_branch_request(&fix, branch, &fix.c2_sha, ScmPolicy::LocalOnly);
    let (gate, _) = admit_pr_gate(&fix.store, &req).unwrap();
    let awaiting = fix
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    let reviewer = Arc::new(CapturingJobReviewer {
        verdicts: Mutex::new(vec![]),
        seen: Mutex::new(vec![]),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(vec![]),
        }),
        check_runner: None,
    };
    let stopped = recover_and_resume_job_branch_gate(&deps, awaiting, req)
        .await
        .unwrap();
    assert_eq!(stopped.status, PrGateStatus::Escalated);
    assert!(stopped.host_checks.is_empty());
    assert!(reviewer.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn added_required_blind_seat_prevents_reusing_old_receipt_on_restart() {
    let branch = "lead/added-blind-seat";
    let fix = setup_job_branch_scratch(branch);
    let preset = |vendor: Vendor, model: &str| polyclave_proto::RolePresetDto {
        role: polyclave_proto::AgentRole::Reviewer,
        vendor,
        model: Some(model.to_owned()),
        reasoning_effort: None,
        updated_at: String::new(),
    };
    fix.store
        .set_review_policy(
            ReviewMode::TokenSaverBlind,
            vec![preset(Vendor::Claude, "claude-sonnet-4-6")],
            2,
            ScmPolicy::LocalOnly,
        )
        .unwrap();

    let mut req = job_branch_request(&fix, branch, &fix.c2_sha, ScmPolicy::LocalOnly);
    req.review_mode = Some(ReviewMode::TokenSaverBlind);
    req.reviewers = vec![ReviewerSpec {
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
        reasoning_effort: None,
    }];
    let (gate, _) = admit_pr_gate(&fix.store, &req).unwrap();
    let plan = review_plan(&fix.mirror, &gate.base_sha, &gate.head_sha).unwrap();
    let receipt = coverage(&plan, &gate.base_sha, &gate.head_sha).unwrap();
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::Reviewing)
        .unwrap();
    fix.store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: Some(receipt),
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: fix.c2_sha.clone(),
                verdict: ReviewVerdict::Approve,
                comments: COMPLETE_REVIEW_REPORT.into(),
                github_review_id: None,
            },
        )
        .unwrap();
    let awaiting = fix
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();

    // Add a newly required reviewer seat under the same mode before restart.
    fix.store
        .set_review_policy(
            ReviewMode::TokenSaverBlind,
            vec![
                preset(Vendor::Claude, "claude-sonnet-4-6"),
                preset(Vendor::Agy, "gemini-4-hydrogen-medium"),
            ],
            2,
            ScmPolicy::LocalOnly,
        )
        .unwrap();
    req.reviewers.push(ReviewerSpec {
        vendor: Vendor::Agy,
        model: "gemini-4-hydrogen-medium".into(),
        reasoning_effort: None,
    });

    struct NeverCalledReviewer;
    impl ReviewerExecutor for NeverCalledReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
            panic!("restart must not check reviewer availability")
        }
        fn run_review<'a>(
            &'a self,
            _req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome>> {
            panic!("restart must not re-run a model review")
        }
    }
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(NeverCalledReviewer),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(vec![]),
        }),
        check_runner: None,
    };

    let stopped = recover_and_resume_job_branch_gate(&deps, awaiting, req)
        .await
        .unwrap();
    assert_eq!(stopped.status, PrGateStatus::Escalated);
    assert!(stopped
        .status_detail
        .as_deref()
        .unwrap_or("")
        .contains("required reviewer seat"));
    assert!(stopped.host_checks.is_empty());
}
