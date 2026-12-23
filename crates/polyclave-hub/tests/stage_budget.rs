//! D19 stage budget and D50 endpoint stop, through the public `DispatchGuard`.

use polyclave_hub::usage::stage_budget::{
    Admission::{Admitted, Replayed},
    Approval,
    BudgetBucket::{self, *},
    BudgetLimits, DispatchGuard, DispatchRequest, DispatchState, LimitRaise, LimitTarget,
    PauseReason, PauseState, RunOutcome, RunRole, StageAuthorization, StageBudgetError as E,
    UsageRecord,
};
use std::sync::{Arc, Barrier, Mutex};

const STAGE: &str = "stage-2";
const EPOCH: u64 = 4;

fn limits() -> BudgetLimits {
    BudgetLimits {
        worker: 4,
        task_review: 2,
        stage_review_full: 1,
        stage_review_incremental: 2,
        cleanup_ticket: 1,
        cleanup_run: 3,
        infra_fault: 2,
        overall: 100,
        consecutive_failures: 3,
    }
}

fn auth(stage: &str, epoch: u64) -> StageAuthorization {
    StageAuthorization::new(stage, ["T1".to_owned(), "T2".to_owned()], epoch).unwrap()
}

fn guard_with(limits: BudgetLimits) -> DispatchGuard {
    DispatchGuard::new(auth(STAGE, EPOCH), limits)
}

fn guard() -> DispatchGuard {
    guard_with(limits())
}

fn approval(id: &str) -> Approval {
    Approval {
        approval_id: id.into(),
        approved_by: "user".into(),
        auth_epoch: EPOCH,
    }
}

fn request(run: &str, bucket: BudgetBucket) -> DispatchRequest {
    let (role, ticket) = match bucket {
        Worker => (RunRole::Worker, Some("T1")),
        CleanupRun => (RunRole::Worker, Some("C1")),
        TaskReview => (RunRole::Reviewer, Some("T1")),
        _ => (RunRole::Reviewer, None),
    };
    DispatchRequest {
        stage_id: STAGE.into(),
        auth_epoch: EPOCH,
        run_id: run.into(),
        attempt_no: 1,
        bucket,
        role,
        ticket_id: ticket.map(Into::into),
        vendor: "vendor-a".into(),
        model: "model-a".into(),
        rework_round: 0,
    }
}

fn usage(request: &DispatchRequest, outcome: RunOutcome) -> UsageRecord {
    UsageRecord {
        event_id: format!("event-{}-{}", request.run_id, request.attempt_no),
        run_id: request.run_id.clone(),
        attempt_no: request.attempt_no,
        role: request.role,
        vendor: request.vendor.clone(),
        model: request.model.clone(),
        duration_secs: Some(60),
        outcome,
        rework_round: request.rework_round,
        input_tokens: None,
        output_tokens: None,
        cost_micro_usd: None,
    }
}

fn run(guard: &mut DispatchGuard, id: &str, bucket: BudgetBucket, outcome: RunOutcome) {
    let request = request(id, bucket);
    assert_eq!(guard.admit_dispatch(request.clone()), Ok(Admitted));
    assert_eq!(guard.confirm_start(id, 1), Ok(Admitted));
    assert_eq!(guard.record_outcome(usage(&request, outcome)), Ok(Admitted));
}

fn used(guard: &DispatchGuard, bucket: BudgetBucket) -> u32 {
    guard.ledger().used(LimitTarget::Bucket(bucket))
}

fn exhausted(bucket: BudgetBucket, limit: u32) -> E {
    E::BudgetExhausted {
        target: LimitTarget::Bucket(bucket),
        limit,
    }
}

fn raise(target: LimitTarget, new_limit: u32) -> LimitRaise {
    LimitRaise {
        target,
        new_limit,
        reason: "vendor outage is over".into(),
    }
}

fn reload(guard: &DispatchGuard) -> DispatchGuard {
    let restored = serde_json::from_str(&serde_json::to_string(guard).unwrap()).unwrap();
    assert_eq!(guard, &restored);
    restored
}

/// The call must fail with `error` and change nothing.
#[track_caller]
fn refused<T: std::fmt::Debug + PartialEq>(
    guard: &mut DispatchGuard,
    error: E,
    call: impl FnOnce(&mut DispatchGuard) -> Result<T, E>,
) {
    let before = guard.clone();
    assert_eq!(call(guard), Err(error));
    assert_eq!(*guard, before);
}

#[test]
fn planned_task_limits_follow_d19() {
    // (planned, worker, review, infra, overall); 20 is the table in D19.
    for (n, worker, review, infra, overall) in [
        (0, 0, 0, 0, 0),
        (1, 2, 1, 1, 3),
        (3, 5, 3, 1, 8),
        (14, 21, 14, 3, 35),
        (20, 30, 20, 4, 50),
    ] {
        assert_eq!(
            BudgetLimits::for_planned_tasks(n),
            BudgetLimits {
                worker,
                task_review: review,
                stage_review_full: 1,
                stage_review_incremental: 2,
                cleanup_ticket: 1,
                cleanup_run: 3,
                infra_fault: infra,
                overall,
                consecutive_failures: 3,
            }
        );
    }
    let mut empty_plan = guard_with(BudgetLimits::for_planned_tasks(0));
    refused(&mut empty_plan, exhausted(Worker, 0), |g| {
        g.admit_dispatch(request("w", Worker))
    });
}

#[test]
fn persisted_stage_limits_match_the_d19_limits() {
    let dir = tempfile::tempdir().unwrap();
    let store = polyclave_store::Store::open(dir.path().join("db.sqlite")).unwrap();
    for (epoch, planned) in [0, 1, 3, 14, 20, u32::MAX].into_iter().enumerate() {
        let repo = format!("/project-{epoch}");
        store.project_hub(&repo, "Hub").unwrap();
        let saved = store
            .authorize_stage(&repo, STAGE, EPOCH, planned, &[], None, "user")
            .unwrap()
            .limits;
        let limits = BudgetLimits::for_planned_tasks(planned);
        assert_eq!(
            (saved.worker, saved.review, saved.cleanup),
            (limits.worker, limits.task_review, limits.cleanup_run)
        );
        assert_eq!(
            (saved.infra_fault, saved.overall),
            (limits.infra_fault, limits.overall)
        );
    }
}

#[test]
fn every_run_bucket_stops_at_its_own_limit_without_borrowing() {
    for (bucket, limit) in [
        (Worker, 4),
        (TaskReview, 2),
        (StageReviewFull, 1),
        (StageReviewIncremental, 2),
        (CleanupRun, 3),
    ] {
        let mut guard = guard();
        let stage_review = matches!(bucket, StageReviewFull | StageReviewIncremental);
        assert_eq!(
            guard.open_cleanup_ticket("C1", approval("cleanup")),
            Ok(Admitted)
        );
        for i in 0..limit {
            run(&mut guard, &format!("r{i}"), bucket, RunOutcome::Succeeded);
        }
        refused(&mut guard, exhausted(bucket, limit), |g| {
            g.admit_dispatch(request("extra", bucket))
        });
        assert_eq!(guard.pause_state(), PauseState::Running);
        for other in [
            Worker,
            TaskReview,
            StageReviewFull,
            StageReviewIncremental,
            CleanupRun,
        ] {
            // Stage reviews are charged to the review account as well.
            let charged = other == bucket || (other == TaskReview && stage_review);
            assert_eq!(used(&guard, other), if charged { limit } else { 0 });
        }
        for other in [
            Worker,
            TaskReview,
            StageReviewFull,
            StageReviewIncremental,
            CleanupRun,
        ] {
            if other == bucket {
                continue;
            }
            let next = request(&format!("{other:?}"), other);
            let review = !matches!(other, Worker | CleanupRun);
            if review && used(&guard, TaskReview) == 2 {
                refused(&mut guard, exhausted(TaskReview, 2), |g| {
                    g.admit_dispatch(next)
                });
            } else {
                assert_eq!(guard.admit_dispatch(next), Ok(Admitted));
            }
        }
    }
}

#[test]
fn stage_reviews_spend_the_review_account_and_keep_their_own_caps() {
    // Room for all: only the sub-caps stop the stage reviews.
    let mut guard = guard_with(BudgetLimits::for_planned_tasks(5));
    for (id, bucket) in [
        ("full", StageReviewFull),
        ("inc1", StageReviewIncremental),
        ("inc2", StageReviewIncremental),
    ] {
        run(&mut guard, id, bucket, RunOutcome::Succeeded);
    }
    assert_eq!(used(&guard, TaskReview), 3);
    assert_eq!(guard.ledger().used(LimitTarget::Overall), 3);
    refused(&mut guard, exhausted(StageReviewFull, 1), |g| {
        g.admit_dispatch(request("full2", StageReviewFull))
    });
    refused(&mut guard, exhausted(StageReviewIncremental, 2), |g| {
        g.admit_dispatch(request("inc3", StageReviewIncremental))
    });
    // N reviews in total, not N + 3.
    run(&mut guard, "t1", TaskReview, RunOutcome::Succeeded);
    run(&mut guard, "t2", TaskReview, RunOutcome::Succeeded);
    refused(&mut guard, exhausted(TaskReview, 5), |g| {
        g.admit_dispatch(request("t3", TaskReview))
    });

    // Job reviews that used the account leave nothing for a stage review.
    let mut guard = guard_with(BudgetLimits::for_planned_tasks(1));
    run(&mut guard, "t1", TaskReview, RunOutcome::Succeeded);
    refused(&mut guard, exhausted(TaskReview, 1), |g| {
        g.admit_dispatch(request("full", StageReviewFull))
    });
}

#[test]
fn a_correction_moves_the_charge_once_and_keeps_the_record() {
    let mut guard = guard();
    run(&mut guard, "w1", Worker, RunOutcome::Failed);
    assert_eq!((used(&guard, Worker), used(&guard, InfraFault)), (1, 0));
    let fix = |g: &mut DispatchGuard, id: &str, reason: &str| {
        g.correct_outcome(id, "w1", 1, RunOutcome::InfraFault, reason, "hub")
    };
    for (id, reason, blank) in [
        (" ", "proof", E::Blank("correction_id")),
        ("c1", "", E::Blank("reason")),
    ] {
        refused(&mut guard, blank, |g| fix(g, id, reason));
    }
    refused(&mut guard, E::Blank("corrected_by"), |g| {
        g.correct_outcome("c1", "w1", 1, RunOutcome::InfraFault, "proof", "")
    });
    assert_eq!(fix(&mut guard, "c1", "vendor status page"), Ok(Admitted));
    assert_eq!((used(&guard, Worker), used(&guard, InfraFault)), (0, 1));
    assert_eq!(guard.ledger().used(LimitTarget::Overall), 1);
    assert_eq!(guard.ledger().consecutive_failures(), 1);
    assert_eq!(guard.pause_state(), PauseState::Running);

    let mut guard = reload(&guard);
    let entry = guard.ledger().dispatch("w1", 1).unwrap();
    let audit = entry.correction.as_ref().unwrap();
    assert_eq!(
        (audit.from, audit.to),
        (RunOutcome::Failed, RunOutcome::InfraFault)
    );
    assert_eq!(
        (audit.reason.as_str(), audit.corrected_by.as_str()),
        ("vendor status page", "hub")
    );
    let DispatchState::Settled { usage: original } = &entry.state else {
        panic!("expected a settled dispatch");
    };
    assert_eq!(original.outcome, RunOutcome::Failed);

    // A replay changes nothing. Neither does a redelivery of the first report.
    let before = guard.clone();
    assert_eq!(fix(&mut guard, "c1", "vendor status page"), Ok(Replayed));
    assert_eq!(
        guard.record_outcome(usage(&request("w1", Worker), RunOutcome::Failed)),
        Ok(Replayed)
    );
    assert_eq!(guard, before);
    refused(&mut guard, E::ConflictingReplay { id: "c1".into() }, |g| {
        fix(g, "c1", "another reason")
    });
    let twice = E::InvalidCorrection {
        from: Some(RunOutcome::InfraFault),
        to: RunOutcome::InfraFault,
    };
    refused(&mut guard, twice, |g| fix(g, "c2", "again"));
}

#[test]
fn only_a_settled_failure_can_become_an_infrastructure_fault() {
    let mut guard = guard();
    run(&mut guard, "ok", Worker, RunOutcome::Succeeded);
    run(&mut guard, "bad", Worker, RunOutcome::Failed);
    assert_eq!(guard.admit_dispatch(request("open", Worker)), Ok(Admitted));
    let infra = RunOutcome::InfraFault;
    for (id, from, to) in [
        ("ok", Some(RunOutcome::Succeeded), infra),
        ("open", None, infra),
        ("bad", Some(RunOutcome::Failed), RunOutcome::Succeeded),
        ("bad", Some(RunOutcome::Failed), RunOutcome::Cancelled),
    ] {
        refused(&mut guard, E::InvalidCorrection { from, to }, |g| {
            g.correct_outcome("c", id, 1, to, "proof", "hub")
        });
    }
    let unknown = E::UnknownDispatch {
        run_id: "bad".into(),
        attempt_no: 2,
    };
    refused(&mut guard, unknown, |g| {
        g.correct_outcome("c", "bad", 2, infra, "proof", "hub")
    });
}

#[test]
fn a_correction_that_fills_the_fault_account_pauses_the_stage() {
    let mut guard = guard();
    run(&mut guard, "w1", Worker, RunOutcome::Failed);
    run(&mut guard, "ok", Worker, RunOutcome::Succeeded);
    run(&mut guard, "w2", Worker, RunOutcome::Failed);
    for (id, state) in [
        ("w1", PauseState::Running),
        ("w2", PauseState::PausedForFault),
    ] {
        assert_eq!(
            guard.correct_outcome(id, id, 1, RunOutcome::InfraFault, "outage", "hub"),
            Ok(Admitted)
        );
        assert_eq!(guard.pause_state(), state);
    }
    let mut guard = reload(&guard);
    assert_eq!(
        guard.pause_reason(),
        Some(PauseReason::InfraFaultLimit { used: 2, limit: 2 })
    );
    refused(&mut guard, E::Paused(PauseState::PausedForFault), |g| {
        g.admit_dispatch(request("w3", Worker))
    });
    // A replay after the resume must not pause the stage again.
    let infra = LimitTarget::Bucket(InfraFault);
    assert_eq!(
        guard.resume(
            PauseState::PausedForFault,
            approval("a"),
            Some(raise(infra, 3))
        ),
        Ok(())
    );
    assert_eq!(
        guard.correct_outcome("w2", "w2", 1, RunOutcome::InfraFault, "outage", "hub"),
        Ok(Replayed)
    );
    assert_eq!(guard.pause_state(), PauseState::Running);
}

#[test]
fn a_run_cannot_be_relabelled_into_another_bucket() {
    let mut guard = guard();
    assert_eq!(
        guard.open_cleanup_ticket("C1", approval("cleanup")),
        Ok(Admitted)
    );
    let out = |ticket: Option<&str>| E::OutOfScope {
        ticket_id: ticket.map(Into::into),
    };
    for (bucket, role, ticket, error) in [
        (
            Worker,
            RunRole::Reviewer,
            Some("T1"),
            E::InvalidBucket {
                bucket: Worker,
                role: RunRole::Reviewer,
            },
        ),
        (
            StageReviewFull,
            RunRole::Worker,
            None,
            E::InvalidBucket {
                bucket: StageReviewFull,
                role: RunRole::Worker,
            },
        ),
        (
            InfraFault,
            RunRole::Worker,
            Some("T1"),
            E::InvalidBucket {
                bucket: InfraFault,
                role: RunRole::Worker,
            },
        ),
        (
            CleanupTicket,
            RunRole::Worker,
            Some("C1"),
            E::InvalidBucket {
                bucket: CleanupTicket,
                role: RunRole::Worker,
            },
        ),
        (Worker, RunRole::Worker, Some("C1"), out(Some("C1"))),
        (CleanupRun, RunRole::Worker, Some("T1"), out(Some("T1"))),
        (Worker, RunRole::Worker, Some("T9"), out(Some("T9"))),
        (Worker, RunRole::Worker, None, out(None)),
        (TaskReview, RunRole::Reviewer, None, out(None)),
        (
            StageReviewFull,
            RunRole::Reviewer,
            Some("T1"),
            out(Some("T1")),
        ),
    ] {
        let request = DispatchRequest {
            bucket,
            role,
            ticket_id: ticket.map(Into::into),
            ..request("r", Worker)
        };
        refused(&mut guard, error, |g| g.admit_dispatch(request));
    }
    // The review of a cleanup ticket belongs to the review account.
    let mut review = request("review", TaskReview);
    review.ticket_id = Some("C1".into());
    assert_eq!(guard.admit_dispatch(review), Ok(Admitted));
}

#[test]
fn one_confirmed_cleanup_ticket_per_stage() {
    let mut guard = guard();
    refused(
        &mut guard,
        E::OutOfScope {
            ticket_id: Some("C1".into()),
        },
        |g| g.admit_dispatch(request("c", CleanupRun)),
    );
    refused(
        &mut guard,
        E::OutOfScope {
            ticket_id: Some("T1".into()),
        },
        |g| g.open_cleanup_ticket("T1", approval("a")),
    );
    assert_eq!(guard.open_cleanup_ticket("C1", approval("a")), Ok(Admitted));
    assert_eq!(guard.open_cleanup_ticket("C1", approval("a")), Ok(Replayed));
    assert_eq!(used(&guard, CleanupTicket), 1);
    refused(&mut guard, E::ApprovalAlreadyUsed("a".into()), |g| {
        g.open_cleanup_ticket("C2", approval("a"))
    });
    refused(&mut guard, exhausted(CleanupTicket, 1), |g| {
        g.open_cleanup_ticket("C2", approval("b"))
    });
    // A ticket is not a Run.
    assert_eq!(guard.ledger().used(LimitTarget::Overall), 0);
}

#[test]
fn overall_cap_stops_every_account() {
    let mut guard = guard_with(BudgetLimits {
        overall: 2,
        ..limits()
    });
    run(&mut guard, "w", Worker, RunOutcome::Succeeded);
    run(&mut guard, "r", TaskReview, RunOutcome::InfraFault);
    let full = E::BudgetExhausted {
        target: LimitTarget::Overall,
        limit: 2,
    };
    for bucket in [Worker, TaskReview, StageReviewFull] {
        refused(&mut guard, full.clone(), |g| {
            g.admit_dispatch(request("next", bucket))
        });
    }
}

#[test]
fn replays_do_not_charge_twice() {
    let mut guard = guard();
    let first = request("w", Worker);
    assert_eq!(guard.admit_dispatch(first.clone()), Ok(Admitted));
    assert_eq!(guard.admit_dispatch(first.clone()), Ok(Replayed));
    assert_eq!(guard.confirm_start("w", 1), Ok(Admitted));
    assert_eq!(guard.confirm_start("w", 1), Ok(Replayed));
    let record = usage(&first, RunOutcome::Failed);
    assert_eq!(guard.record_outcome(record.clone()), Ok(Admitted));

    // Replays after a restart, by event ID and by run and attempt.
    let mut guard = reload(&guard);
    let settled = guard.clone();
    assert_eq!(guard.record_outcome(record.clone()), Ok(Replayed));
    let redelivered = UsageRecord {
        event_id: "redelivered".into(),
        ..record.clone()
    };
    assert_eq!(guard.record_outcome(redelivered), Ok(Replayed));
    assert_eq!(guard.admit_dispatch(first.clone()), Ok(Replayed));
    assert_eq!(guard, settled);
    assert_eq!(used(&guard, Worker), 1);
    assert_eq!(guard.ledger().consecutive_failures(), 1);

    // The same key with other content is a conflict.
    let mut changed = first.clone();
    changed.model = "model-b".into();
    refused(&mut guard, E::ConflictingReplay { id: "w".into() }, |g| {
        g.admit_dispatch(changed)
    });
    let conflict = E::ConflictingReplay {
        id: record.event_id.clone(),
    };
    let changed = UsageRecord {
        outcome: RunOutcome::Succeeded,
        ..record.clone()
    };
    refused(&mut guard, conflict.clone(), |g| g.record_outcome(changed));

    // Another attempt is another charge, and cannot reuse the first event ID.
    let second = DispatchRequest {
        attempt_no: 2,
        ..first
    };
    assert_eq!(guard.admit_dispatch(second.clone()), Ok(Admitted));
    assert_eq!(used(&guard, Worker), 2);
    let reused = UsageRecord {
        event_id: record.event_id,
        ..usage(&second, RunOutcome::Failed)
    };
    refused(&mut guard, conflict, |g| g.record_outcome(reused));
    refused(
        &mut guard,
        E::UnknownDispatch {
            run_id: "ghost".into(),
            attempt_no: 1,
        },
        |g| g.record_outcome(usage(&request("ghost", Worker), RunOutcome::Succeeded)),
    );
}

#[test]
fn unknown_cost_stays_none_in_records_totals_and_json() {
    let mut guard = guard();
    run(&mut guard, "unknown", Worker, RunOutcome::Succeeded);
    let model_a = ("vendor-a".to_owned(), "model-a".to_owned());
    let totals = guard.ledger().usage_by_model()[&model_a].clone();
    assert_eq!((totals.runs, totals.duration_secs), (1, Some(60)));
    assert_eq!((totals.cost_micro_usd, totals.cost_unknown_runs), (None, 1));
    assert_eq!(totals.input_tokens, None);
    assert_eq!(totals.output_tokens, None);

    let json = serde_json::to_value(&guard).unwrap();
    let stored = &json["ledger"]["dispatches"][0]["state"]["usage"];
    assert!(stored.as_object().unwrap().contains_key("cost_micro_usd"));
    assert!(stored["cost_micro_usd"].is_null());
    assert!(stored["input_tokens"].is_null());

    // A reported zero differs from unknown, and the gap stays visible in sums.
    for (id, cost) in [("free", 0), ("paid", 250)] {
        let request = request(id, Worker);
        assert_eq!(guard.admit_dispatch(request.clone()), Ok(Admitted));
        let mut record = usage(&request, RunOutcome::Succeeded);
        record.cost_micro_usd = Some(cost);
        if id == "paid" {
            record.model = "model-b".into();
        }
        assert_eq!(guard.record_outcome(record), Ok(Admitted));
    }
    let by_model = reload(&guard).ledger().usage_by_model();
    let a = &by_model[&model_a];
    assert_eq!(
        (a.runs, a.cost_micro_usd, a.cost_unknown_runs),
        (2, Some(0), 1)
    );
    let b = &by_model[&("vendor-a".to_owned(), "model-b".to_owned())];
    assert_eq!(
        (b.runs, b.cost_micro_usd, b.cost_unknown_runs),
        (1, Some(250), 0)
    );
}

#[test]
fn infra_fault_limit_pauses_and_needs_an_audited_raise() {
    let mut guard = guard();
    run(&mut guard, "w1", Worker, RunOutcome::InfraFault);
    assert_eq!(guard.pause_state(), PauseState::Running);
    // The fault account pays, so quality rework keeps its budget.
    assert_eq!((used(&guard, Worker), used(&guard, InfraFault)), (0, 1));
    assert_eq!(guard.ledger().used(LimitTarget::Overall), 1);
    // A success between the faults must not hide the second one.
    run(&mut guard, "w2", Worker, RunOutcome::Succeeded);
    run(&mut guard, "w3", Worker, RunOutcome::InfraFault);

    let mut guard = reload(&guard);
    assert_eq!(guard.pause_state(), PauseState::PausedForFault);
    assert_eq!(
        guard.pause_reason(),
        Some(PauseReason::InfraFaultLimit { used: 2, limit: 2 })
    );
    let paused = E::Paused(PauseState::PausedForFault);
    refused(&mut guard, paused.clone(), |g| {
        g.admit_dispatch(request("w4", Worker))
    });
    refused(&mut guard, paused, |g| {
        g.open_cleanup_ticket("C1", approval("c"))
    });

    let hold = PauseState::PausedForFault;
    let infra = LimitTarget::Bucket(InfraFault);
    let still = E::FaultLimitStillReached { used: 2, limit: 2 };
    refused(&mut guard, still.clone(), |g| {
        g.resume(hold, approval("a"), None)
    });
    refused(&mut guard, still, |g| {
        let other = raise(LimitTarget::Bucket(Worker), 9);
        g.resume(hold, approval("a"), Some(other))
    });
    refused(&mut guard, E::NotARaise { from: 2, to: 2 }, |g| {
        g.resume(hold, approval("a"), Some(raise(infra, 2)))
    });
    refused(&mut guard, E::Blank("approved_by"), |g| {
        let mut anonymous = approval("a");
        anonymous.approved_by = " ".into();
        g.resume(hold, anonymous, Some(raise(infra, 3)))
    });
    refused(&mut guard, E::Blank("reason"), |g| {
        let mut unexplained = raise(infra, 3);
        unexplained.reason = String::new();
        g.resume(hold, approval("a"), Some(unexplained))
    });

    assert_eq!(
        guard.resume(hold, approval("a"), Some(raise(infra, 3))),
        Ok(())
    );
    assert_eq!(guard.pause_state(), PauseState::Running);
    assert_eq!(guard.pause_reason(), None);
    let [entry] = guard.ledger().adjustments() else {
        panic!("expected one audit entry");
    };
    assert_eq!((entry.target, entry.from, entry.to), (infra, 2, 3));
    assert_eq!(entry.approval, approval("a"));
    assert_eq!(entry.reason, "vendor outage is over");

    // The next fault reaches the raised limit; the old approval cannot be replayed.
    run(&mut guard, "w5", Worker, RunOutcome::InfraFault);
    assert_eq!(guard.pause_state(), PauseState::PausedForFault);
    refused(&mut guard, E::ApprovalAlreadyUsed("a".into()), |g| {
        g.resume(hold, approval("a"), Some(raise(infra, 4)))
    });
}

#[test]
fn consecutive_failures_pause_and_resume_restarts_the_count() {
    let mut guard = guard_with(BudgetLimits {
        worker: 20,
        ..limits()
    });
    run(&mut guard, "f1", Worker, RunOutcome::Failed);
    run(&mut guard, "f2", Worker, RunOutcome::Failed);
    run(&mut guard, "ok", Worker, RunOutcome::Succeeded);
    run(&mut guard, "f3", Worker, RunOutcome::Failed);
    run(&mut guard, "stop", Worker, RunOutcome::Cancelled);
    run(&mut guard, "f4", TaskReview, RunOutcome::InfraFault);
    assert_eq!(guard.pause_state(), PauseState::Running);
    run(&mut guard, "f5", Worker, RunOutcome::Failed);
    assert_eq!(
        guard.pause_reason(),
        Some(PauseReason::ConsecutiveFailures { count: 3, limit: 3 })
    );
    assert_eq!(
        guard.resume(PauseState::PausedForFault, approval("a"), None),
        Ok(())
    );
    assert!(guard.ledger().adjustments().is_empty());
    run(&mut guard, "f6", Worker, RunOutcome::Failed);
    run(&mut guard, "f7", Worker, RunOutcome::Failed);
    assert_eq!(guard.pause_state(), PauseState::Running);
    run(&mut guard, "f8", Worker, RunOutcome::Failed);
    assert_eq!(guard.pause_state(), PauseState::PausedForFault);
}

#[test]
fn raising_a_limit_alone_is_audited_and_opens_only_that_account() {
    let mut guard = guard_with(BudgetLimits {
        task_review: 3,
        ..limits()
    });
    for (id, bucket) in [
        ("full", StageReviewFull),
        ("t1", TaskReview),
        ("t2", TaskReview),
    ] {
        run(&mut guard, id, bucket, RunOutcome::Succeeded);
    }
    let target = LimitTarget::Bucket(StageReviewFull);
    assert_eq!(guard.raise_limit(approval("a"), raise(target, 2)), Ok(()));
    assert_eq!(guard.ledger().adjustments().len(), 1);
    assert_eq!(guard.ledger().remaining(target), 1);
    // The raised sub-cap brings no review Runs of its own.
    for (id, bucket) in [("t3", TaskReview), ("full2", StageReviewFull)] {
        refused(&mut guard, exhausted(TaskReview, 3), |g| {
            g.admit_dispatch(request(id, bucket))
        });
    }
    let account = LimitTarget::Bucket(TaskReview);
    assert_eq!(guard.raise_limit(approval("b"), raise(account, 4)), Ok(()));
    run(&mut guard, "full2", StageReviewFull, RunOutcome::Succeeded);
}

#[test]
fn release_needs_proof_and_never_reopens_the_same_key() {
    let mut guard = guard();
    let first = request("w", Worker);
    assert_eq!(guard.admit_dispatch(first.clone()), Ok(Admitted));
    refused(&mut guard, E::Blank("proof"), |g| {
        g.release_unexecuted("w", 1, " ")
    });
    for _ in 0..2 {
        assert_eq!(guard.release_unexecuted("w", 1, "spawn failed"), Ok(()));
    }
    assert_eq!(used(&guard, Worker), 0);
    assert_eq!(guard.ledger().used(LimitTarget::Overall), 0);
    let closed = E::DispatchClosed("released");
    refused(&mut guard, closed.clone(), |g| {
        g.admit_dispatch(first.clone())
    });
    refused(&mut guard, closed.clone(), |g| g.confirm_start("w", 1));
    refused(&mut guard, closed, |g| {
        g.record_outcome(usage(&first, RunOutcome::Succeeded))
    });
    run(&mut guard, "done", Worker, RunOutcome::Succeeded);
    refused(&mut guard, E::DispatchClosed("settled"), |g| {
        g.release_unexecuted("done", 1, "refund")
    });
}

#[test]
fn stage_endpoint_blocks_every_later_dispatch_and_pending_start() {
    let mut guard = guard();
    let running = request("running", Worker);
    assert_eq!(guard.admit_dispatch(running.clone()), Ok(Admitted));
    assert_eq!(guard.confirm_start("running", 1), Ok(Admitted));
    let reserved = request("reserved", Worker);
    assert_eq!(guard.admit_dispatch(reserved.clone()), Ok(Admitted));
    assert_eq!(guard.reach_stage_endpoint(STAGE, EPOCH), Ok(()));

    let mut guard = reload(&guard);
    assert!(guard.authorization().stage_endpoint_reached());
    assert_eq!(guard.pause_state(), PauseState::PausedAtStageEndpoint);
    assert_eq!(
        guard.pause_reason(),
        Some(PauseReason::StageEndpointReached)
    );
    for bucket in [Worker, TaskReview, StageReviewFull, StageReviewIncremental] {
        refused(&mut guard, E::StageEndpointReached, |g| {
            g.admit_dispatch(request("late", bucket))
        });
    }
    // Neither a replayed admission nor a pending reservation may launch.
    refused(&mut guard, E::StageEndpointReached, |g| {
        g.admit_dispatch(reserved)
    });
    refused(&mut guard, E::StageEndpointReached, |g| {
        g.confirm_start("reserved", 1)
    });
    refused(
        &mut guard,
        E::NotResumable(PauseState::PausedAtStageEndpoint),
        |g| g.resume(PauseState::PausedAtStageEndpoint, approval("a"), None),
    );

    let next = || auth("stage-3", EPOCH + 1);
    refused(&mut guard, E::UnsettledDispatches(2), |g| {
        g.enter_next_stage(approval("a"), next(), limits())
    });
    assert_eq!(
        guard.release_unexecuted("reserved", 1, "never launched"),
        Ok(())
    );
    // Work that was in flight still reports.
    assert_eq!(
        guard.record_outcome(usage(&running, RunOutcome::Succeeded)),
        Ok(Admitted)
    );

    refused(&mut guard, E::Blank("approval_id"), |g| {
        g.enter_next_stage(approval(""), next(), limits())
    });
    refused(
        &mut guard,
        E::EpochNotNewer {
            current: EPOCH,
            proposed: EPOCH,
        },
        |g| g.enter_next_stage(approval("a"), auth("stage-3", EPOCH), limits()),
    );
    refused(&mut guard, E::StageAlreadyUsed(STAGE.into()), |g| {
        g.enter_next_stage(approval("a"), auth(STAGE, EPOCH + 1), limits())
    });
    assert_eq!(
        guard.enter_next_stage(approval("a"), next(), limits()),
        Ok(())
    );
    assert_eq!(guard.pause_state(), PauseState::Running);
    assert_eq!(used(&guard, Worker), 0);
    assert_eq!(guard.closed_stages().len(), 1);
    assert_eq!(guard.closed_stages()[0].stage_id(), STAGE);
    // Messages of the finished stage cannot act on the new one.
    let stale_stage = E::StageMismatch {
        expected: "stage-3".into(),
        actual: STAGE.into(),
    };
    refused(&mut guard, stale_stage.clone(), |g| {
        g.admit_dispatch(request("old", Worker))
    });
    refused(&mut guard, stale_stage, |g| {
        g.reach_stage_endpoint(STAGE, EPOCH)
    });
}

#[test]
fn next_stage_requires_the_endpoint() {
    refused(&mut guard(), E::EndpointNotReached, |g| {
        g.enter_next_stage(approval("a"), auth("stage-3", EPOCH + 1), limits())
    });
}

#[test]
fn concurrent_dispatches_never_cross_the_endpoint_or_the_limit() {
    const THREADS: usize = 16;
    let shared = Arc::new(Mutex::new(guard()));
    let barrier = Arc::new(Barrier::new(THREADS + 1));
    let workers: Vec<_> = (0..THREADS)
        .map(|i| {
            let (shared, barrier) = (shared.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                let mut guard = shared.lock().unwrap();
                let at_endpoint = guard.authorization().stage_endpoint_reached();
                let result = guard.admit_dispatch(request(&format!("r{i}"), Worker));
                (at_endpoint, result)
            })
        })
        .collect();
    barrier.wait();
    let at_endpoint = {
        let mut guard = shared.lock().unwrap();
        guard.reach_stage_endpoint(STAGE, EPOCH).unwrap();
        used(&guard, Worker)
    };
    let mut admitted = 0;
    for worker in workers {
        match worker.join().unwrap() {
            (true, result) => assert_eq!(result, Err(E::StageEndpointReached)),
            (false, Ok(Admitted)) => admitted += 1,
            (false, result) => assert_eq!(result, Err(exhausted(Worker, 4))),
        }
    }
    let guard = shared.lock().unwrap();
    assert!(admitted <= 4);
    assert_eq!(admitted, at_endpoint);
    assert_eq!(used(&guard, Worker), at_endpoint);
}

#[test]
fn concurrent_dispatches_share_the_last_slot_once() {
    let mut start = guard();
    for i in 0..3 {
        run(&mut start, &format!("w{i}"), Worker, RunOutcome::Succeeded);
    }
    let shared = Mutex::new(start);
    let barrier = Barrier::new(8);
    let admitted = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let (shared, barrier) = (&shared, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    let request = request(&format!("last{i}"), Worker);
                    shared.lock().unwrap().admit_dispatch(request).is_ok()
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(|ok| *ok)
            .count()
    });
    assert_eq!(admitted, 1);
}

#[test]
fn stale_and_future_epochs_are_rejected() {
    let mut guard = guard();
    let reserved = request("reserved", Worker);
    assert_eq!(guard.admit_dispatch(reserved.clone()), Ok(Admitted));
    for epoch in [EPOCH - 1, EPOCH + 1] {
        let wrong = E::EpochMismatch {
            expected: EPOCH,
            actual: epoch,
        };
        let mut late = request("late", Worker);
        late.auth_epoch = epoch;
        refused(&mut guard, wrong.clone(), |g| g.admit_dispatch(late));
        refused(&mut guard, wrong.clone(), |g| {
            g.reach_stage_endpoint(STAGE, epoch)
        });
        refused(&mut guard, wrong, |g| {
            let mut stale = approval("a");
            stale.auth_epoch = epoch;
            g.raise_limit(stale, raise(LimitTarget::Overall, 200))
        });
    }

    // A handover to a new epoch stops reservations of the old one.
    refused(
        &mut guard,
        E::EpochNotNewer {
            current: EPOCH,
            proposed: EPOCH - 1,
        },
        |g| g.renew_authorization(approval("a"), auth(STAGE, EPOCH - 1)),
    );
    assert_eq!(
        guard.renew_authorization(approval("a"), auth(STAGE, EPOCH + 1)),
        Ok(())
    );
    let stale = E::EpochMismatch {
        expected: EPOCH + 1,
        actual: EPOCH,
    };
    refused(&mut guard, stale.clone(), |g| {
        g.admit_dispatch(reserved.clone())
    });
    refused(&mut guard, stale, |g| g.confirm_start("reserved", 1));
    // A Run that had started under the old epoch still reports its usage.
    assert_eq!(
        guard.record_outcome(usage(&reserved, RunOutcome::Succeeded)),
        Ok(Admitted)
    );
    assert_eq!(used(&guard, Worker), 1);
}

#[test]
fn revocation_ends_only_with_a_renewed_authorization() {
    let mut guard = guard();
    assert_eq!(
        guard.open_cleanup_ticket("C1", approval("cleanup")),
        Ok(Admitted)
    );
    run(&mut guard, "w", Worker, RunOutcome::Succeeded);
    guard.revoke("user stopped the stage");
    let mut guard = reload(&guard);
    assert_eq!(guard.pause_state(), PauseState::Revoked);
    refused(&mut guard, E::Revoked, |g| {
        g.admit_dispatch(request("next", Worker))
    });
    refused(&mut guard, E::NotResumable(PauseState::Revoked), |g| {
        g.resume(PauseState::Revoked, approval("a"), None)
    });
    refused(
        &mut guard,
        E::OutOfScope {
            ticket_id: Some("C1".into()),
        },
        |g| {
            let widened = StageAuthorization::new(STAGE, ["C1".to_owned()], EPOCH + 1)?;
            g.renew_authorization(approval("a"), widened)
        },
    );
    assert_eq!(
        guard.renew_authorization(approval("a"), auth(STAGE, EPOCH + 1)),
        Ok(())
    );
    assert_eq!(guard.pause_state(), PauseState::Running);
    // The renewed authorization does not reset the budget.
    assert_eq!(used(&guard, Worker), 1);
}

#[test]
fn lifting_one_hold_keeps_the_others() {
    let mut guard = guard_with(BudgetLimits {
        consecutive_failures: 1,
        ..limits()
    });
    let failing = request("w", Worker);
    assert_eq!(guard.admit_dispatch(failing.clone()), Ok(Admitted));
    assert_eq!(guard.pause_for_user_decision("choose an option"), Ok(()));
    assert_eq!(guard.reach_stage_endpoint(STAGE, EPOCH), Ok(()));
    // A late fault must not replace the endpoint stop with a weaker pause.
    assert_eq!(
        guard.record_outcome(usage(&failing, RunOutcome::Failed)),
        Ok(Admitted)
    );
    assert_eq!(guard.pause_state(), PauseState::PausedAtStageEndpoint);
    refused(
        &mut guard,
        E::Paused(PauseState::PausedForUserDecision),
        |g| g.enter_next_stage(approval("n"), auth("stage-3", EPOCH + 1), limits()),
    );
    for (id, hold) in [
        ("a", PauseState::PausedForFault),
        ("b", PauseState::PausedForUserDecision),
    ] {
        assert_eq!(guard.resume(hold, approval(id), None), Ok(()));
        assert_eq!(guard.pause_state(), PauseState::PausedAtStageEndpoint);
        refused(&mut guard, E::NotResumable(hold), |g| {
            g.resume(hold, approval("c"), None)
        });
    }
    // Renewing the same stage does not pass its endpoint either.
    assert_eq!(
        guard.renew_authorization(approval("d"), auth(STAGE, EPOCH + 1)),
        Ok(())
    );
    assert_eq!(guard.pause_state(), PauseState::PausedAtStageEndpoint);
}

#[test]
fn json_round_trip_keeps_every_kind_of_state() {
    let mut guard = guard();
    assert_eq!(guard.open_cleanup_ticket("C1", approval("c")), Ok(Admitted));
    run(&mut guard, "settled", Worker, RunOutcome::InfraFault);
    for id in ["reserved", "started", "released"] {
        assert_eq!(guard.admit_dispatch(request(id, Worker)), Ok(Admitted));
    }
    assert_eq!(guard.confirm_start("started", 1), Ok(Admitted));
    assert_eq!(guard.release_unexecuted("released", 1, "no spawn"), Ok(()));
    assert_eq!(
        guard.raise_limit(approval("r"), raise(LimitTarget::Overall, 200)),
        Ok(())
    );
    assert_eq!(guard.pause_for_user_decision("choose"), Ok(()));
    guard.revoke("stop");
    let restored = reload(&guard);
    assert_eq!(restored.ledger().dispatches().len(), 4);
    assert_eq!(
        restored.ledger().dispatch("started", 1).unwrap().state,
        DispatchState::Started
    );

    // A field this version does not know could be a stop, so it is not dropped.
    let mut json = serde_json::to_value(&guard).unwrap();
    json["future_hold"] = true.into();
    assert!(serde_json::from_value::<DispatchGuard>(json).is_err());
}
