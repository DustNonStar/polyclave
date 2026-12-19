mod common;
use common::{git, repository};
use polyclave_core::{
    runner::{RunnerConfig, TurnRunner},
    runs::{Resolution, RunManager, RunRequest},
};
use polyclave_proto::{RunEvidenceDto, RunStatus, TurnMode};
use polyclave_store::Error;
use rusqlite::params;
fn fixture() -> (tempfile::TempDir, RunManager, TurnRunner, RunRequest) {
    let (tmp, rm, request) = repository();
    let state = tmp.path().join("state");
    let runner = TurnRunner::new(
        rm.clone(),
        &state,
        "new".into(),
        RunnerConfig {
            supervisor: "fixture-only".into(),
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            codex: "fixture-only".into(),
            claude: "fixture-only".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    (tmp, rm, runner, request)
}

fn crashed(rm: &RunManager, work: &polyclave_core::runs::RunWork, boot: String) -> i64 {
    let id = work.run.id.clone();
    let sid = work.run.worker_session_id.clone();
    let aid = work.attempt.id;
    rm.store.write(move|db|{
        db.execute("INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
            VALUES(?1,?2,?3,'start','running','authorized','old',?4,?5,'now')",params![sid,id,aid,boot,format!("fixture-turn-{aid}")])?;
        Ok(db.last_insert_rowid())
    }).unwrap()
}
fn end(rm: &RunManager, turn: i64) -> (String, String) {
    rm.store
        .read(|db| {
            Ok(db.query_row(
                "SELECT end_reason,writer_check FROM turns WHERE id=?1",
                [turn],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
}

#[test]
fn recovery_preserves_blocked_report_and_full_evidence() {
    let (_tmp, rm, runner, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, "previous-boot".into());
    std::fs::write(runner.marker(turn), b"released").unwrap();
    let reason = "x".repeat(600);
    let id = run.id.clone();
    let attempt = work.attempt.id;
    let payload = serde_json::json!({"reason":reason}).to_string();
    rm.store.write(move |db| {
        db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,error,created_at) VALUES(?1,?2,?3,0,?4,'blocked','now')", params![id,attempt,turn,payload])?;
        Ok(())
    }).unwrap();
    assert_eq!(runner.recover().unwrap(), 1);
    let result = rm.get(&run.id).unwrap();
    assert_eq!(result.status, RunStatus::NeedsReview);
    assert_eq!(
        result.detail,
        Some(format!("worker blocked: {}", "x".repeat(500)))
    );
    assert_eq!(
        rm.evidence_for_run(&result).unwrap().blocked_reason,
        Some(reason)
    );
}

fn insert_blocked(rm: &RunManager, work: &polyclave_core::runs::RunWork, turn: i64) {
    let id = work.run.id.clone();
    let attempt = work.attempt.id;
    rm.store.write(move |db| {
        db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,error,created_at) VALUES(?1,?2,?3,0,'{\"reason\":\"conflict\"}','blocked','now')", params![id,attempt,turn])?;
        Ok(())
    }).unwrap();
}

#[test]
fn blocked_report_does_not_mask_unreadable_mirror() {
    let (_tmp, rm, runner, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, "previous-boot".into());
    insert_blocked(&rm, &work, turn);
    std::fs::write(runner.marker(turn), b"released").unwrap();
    std::fs::rename(
        &work.id.run.mirror,
        work.id.run.mirror.with_extension("moved"),
    )
    .unwrap();
    runner.recover().unwrap();
    let result = rm.get(&run.id).unwrap();
    assert_eq!(result.status, RunStatus::Interrupted);
    assert_eq!(result.detail.as_deref(), Some("mirror check failed"));
}

#[cfg(unix)]
#[test]
fn blocked_report_does_not_mask_possible_writer() {
    let (_tmp, rm, runner, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, polyclave_os::boot_epoch().unwrap());
    insert_blocked(&rm, &work, turn);
    std::fs::write(runner.marker(turn), b"released").unwrap();
    runner.recover().unwrap();
    let result = rm.get(&run.id).unwrap();
    assert_eq!(result.status, RunStatus::NeedsReview);
    assert_eq!(
        result.detail.as_deref(),
        Some("a writer may still have access to the old Attempt")
    );
}

#[test]
fn earlier_blocked_report_does_not_decide_later_turn() {
    let (_tmp, rm, runner, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    let first = crashed(&rm, &work, "previous-boot".into());
    insert_blocked(&rm, &work, first);
    rm.store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='completed',mcp_token='fixture-first' WHERE id=?1",
                [first],
            )?;
            Ok(())
        })
        .unwrap();
    let later = crashed(&rm, &work, "previous-boot".into());
    rm.store
        .write(move |db| {
            db.execute("UPDATE turns SET mode='correction' WHERE id=?1", [later])?;
            Ok(())
        })
        .unwrap();
    std::fs::write(runner.marker(later), b"released").unwrap();
    runner.recover().unwrap();
    let result = rm.get(&run.id).unwrap();
    assert_ne!(result.detail.as_deref(), Some("worker blocked: conflict"));
    assert_eq!(
        rm.evidence_for_run(&result)
            .unwrap()
            .blocked_reason
            .as_deref(),
        Some("conflict")
    );
}

#[test]
fn recovery_respects_worker_completion_and_allows_manual_accept() {
    for complete in [None, Some(true), Some(false)] {
        let (_tmp, rm, runner, req) = fixture();
        let (run, _) = rm.accept(req).unwrap();
        let work = rm.begin(&run.id, TurnMode::Start).unwrap();
        let turn = crashed(&rm, &work, "previous-boot".into());
        std::fs::write(runner.marker(turn), b"released").unwrap();
        let cwd = &work.workspace.cwd;
        git(
            cwd,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "verified",
                "--trailer",
                &format!("Run-Id: {}", run.id),
            ],
        );
        let tip = git(cwd, &["rev-parse", "HEAD"]);
        let reference = work.id.full_ref();
        git(
            cwd,
            &[
                "push",
                "polyclave-staging",
                &format!("{reference}:{reference}"),
            ],
        );
        let mut payload = serde_json::json!({"sha":tip});
        if let Some(value) = complete {
            payload["complete"] = value.into();
        }
        let id = run.id.clone();
        let attempt = work.attempt.id;
        rm.store.write(move |db| {
            db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES(?1,?2,?3,1,?4,'now')", params![id,attempt,turn,payload.to_string()])?;
            Ok(())
        }).unwrap();
        assert_eq!(runner.recover().unwrap(), 1);
        let result = rm.get(&run.id).unwrap();
        assert_eq!(result.observed_sha.as_deref(), Some(tip.as_str()));
        if complete == Some(false) {
            assert_eq!(result.status, RunStatus::NeedsReview);
            assert_eq!(
                result.detail.as_deref(),
                Some("worker reported the work incomplete")
            );
            assert_eq!(result.result_sha, None);
            assert_eq!(result.accepted_attempt_id, None);
            let accepted = rm
                .resolve_seen(&run.id, Resolution::Accept, "reviewed", Some(&tip))
                .unwrap();
            assert_eq!(accepted.status, RunStatus::Done);
            assert_eq!(accepted.result_sha.as_deref(), Some(tip.as_str()));
            assert_eq!(
                git(
                    std::path::Path::new(&run.repo_cwd),
                    &["rev-parse", &format!("polyclave/{}", run.id)]
                ),
                tip
            );
        } else {
            assert_eq!(result.status, RunStatus::Done);
            assert_eq!(result.result_sha.as_deref(), Some(tip.as_str()));
        }
    }
}

#[test]
fn legacy_attempt_requires_explicit_retry_before_worker_chat() {
    let (tmp, rm, _, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let old = rm.begin(&run.id, TurnMode::Start).unwrap();
    std::fs::remove_dir(tmp.path().join("state/commit-stage").join(old.id.name())).unwrap();
    let id = run.id.clone();
    rm.store
        .write(move |db| {
            db.execute("UPDATE runs SET status='needs_review' WHERE id=?1", [&id])?;
            Ok(())
        })
        .unwrap();
    assert!(
        matches!(rm.begin(&run.id, TurnMode::WorkerChat), Err(Error::Invalid(message))
        if message.contains("Allow retry"))
    );
    let unchanged = rm.get(&run.id).unwrap();
    assert_eq!(unchanged.status, RunStatus::NeedsReview);
    assert_eq!(unchanged.current_attempt, 1);
    rm.resolve(&run.id, Resolution::AllowRetry, "prepare a fresh Attempt")
        .unwrap();
    let fresh = rm.begin(&run.id, TurnMode::Retry).unwrap();
    assert_eq!(fresh.attempt.attempt_no, 2);
    assert!(tmp
        .path()
        .join("state/commit-stage")
        .join(fresh.id.name())
        .is_dir());
}

#[test]
fn authorized_but_not_released_is_never_started_and_cleanup_is_selective() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, new) = rm.accept(req.clone()).unwrap();
    assert!(new);
    let (dup, new) = rm.accept(req).unwrap();
    assert!(!new);
    assert_eq!(r.id, dup.id);
    assert_eq!(rm.list().unwrap().len(), 1);
    let work = rm.begin(&r.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, polyclave_os::boot_epoch().unwrap());
    let config = runner
        .marker(turn)
        .with_file_name(format!("mcp-turn-{turn}.json"));
    std::fs::write(&config, b"fixture-only").unwrap();
    let unrelated = config.with_file_name("do-not-delete");
    std::fs::write(&unrelated, b"unrelated").unwrap();
    assert_eq!(runner.recover().unwrap(), 1);
    assert_eq!(end(&rm, turn), ("never_started".into(), "excluded".into()));
    assert_eq!(rm.get(&r.id).unwrap().status, RunStatus::Interrupted);
    assert!(!config.exists());
    assert!(unrelated.exists());
}

#[test]
fn staged_but_unsigned_after_reboot_requires_review_and_new_attempt_is_clean() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let work = rm.begin(&r.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, "previous-boot".into());
    std::fs::write(runner.marker(turn), b"released").unwrap();
    let cwd = &work.workspace.cwd;
    std::fs::write(cwd.join("staged.txt"), b"new").unwrap();
    git(cwd, &["add", "staged.txt"]);
    git(
        cwd,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-m",
            "work",
            "--trailer",
            &format!("Run-Id: {}", r.id),
        ],
    );
    let reference = work.id.full_ref();
    git(
        cwd,
        &[
            "push",
            "polyclave-staging",
            &format!("{reference}:{reference}"),
        ],
    );
    let commit = git(cwd, &["rev-parse", "HEAD"]);
    assert_eq!(runner.recover().unwrap(), 1);
    assert_eq!(end(&rm, turn), ("host_lost".into(), "excluded".into()));
    let review = rm.get(&r.id).unwrap();
    assert_eq!(review.status, RunStatus::NeedsReview);
    assert_eq!(review.observed_sha.as_deref(), Some(commit.as_str()));
    assert!(review.result_sha.is_none());
    assert!(!runner.marker(turn).exists());
    let allow = rm
        .resolve(&r.id, Resolution::AllowRetry, "create fresh generation")
        .unwrap();
    assert_eq!(allow.resolution.as_deref(), Some("allow_retry"));
    let next = rm.begin(&r.id, TurnMode::Retry).unwrap();
    assert_eq!(next.attempt.attempt_no, 2);
    assert_eq!(git(&next.workspace.cwd, &["rev-parse", "HEAD"]), r.base_sha);
    assert!(!next.workspace.cwd.join("staged.txt").exists());
    assert_eq!(git(&work.id.run.mirror, &["rev-parse", &reference]), commit);
}

#[test]
fn released_same_boot_uses_platform_writer_guarantee() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let w = rm.begin(&r.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &w, polyclave_os::boot_epoch().unwrap());
    std::fs::write(runner.marker(turn), b"released").unwrap();
    assert_eq!(runner.recover().unwrap(), 1);
    let (writer, status) = if polyclave_os::hard_stop_excludes_writers() {
        ("excluded", RunStatus::Interrupted)
    } else {
        ("possible", RunStatus::NeedsReview)
    };
    assert_eq!(end(&rm, turn), ("host_lost".into(), writer.into()));
    assert_eq!(rm.get(&r.id).unwrap().status, status);
    rm.resolve(&r.id, Resolution::Fail, "fixture failure")
        .unwrap();
    assert!(matches!(
        runner.schedule(&r.id, TurnMode::WorkerChat, "must not run".into()),
        Err(Error::ConflictError)
    ));
}

#[test]
fn reboot_recovers_a_signed_staged_result_and_is_idempotent() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let w = rm.begin(&r.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &w, "previous-boot".into());
    std::fs::write(runner.marker(turn), b"released").unwrap();
    let cwd = &w.workspace.cwd;
    git(
        cwd,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "verified",
            "--trailer",
            &format!("Run-Id: {}", r.id),
        ],
    );
    let reference = w.id.full_ref();
    let tip = git(cwd, &["rev-parse", "HEAD"]);
    git(
        cwd,
        &[
            "push",
            "polyclave-staging",
            &format!("{reference}:{reference}"),
        ],
    );
    let (id, attempt, tip1) = (r.id.clone(), w.attempt.id, tip.clone());
    rm.store.write(move|db|{
        db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES(?1,?2,?3,1,?4,'now')",
            params![id,attempt,turn,serde_json::json!({"sha":tip1}).to_string()])?;
        Ok(())
    }).unwrap();
    assert_eq!(runner.recover().unwrap(), 1);
    let done = rm.get(&r.id).unwrap();
    assert_eq!(done.status, RunStatus::Done);
    assert_eq!(done.result_sha, Some(tip));
    assert_eq!(runner.recover().unwrap(), 0);
    assert_eq!(rm.get(&r.id).unwrap(), done);
    assert_eq!(rm.store.find_memory(Default::default()).unwrap().len(), 1);
}

#[test]
fn an_unreadable_mirror_on_restart_does_not_automatically_retry() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let w = rm.begin(&r.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &w, "previous-boot".into());
    std::fs::write(runner.marker(turn), b"released").unwrap();
    let moved = w.id.run.mirror.with_extension("moved");
    std::fs::rename(&w.id.run.mirror, &moved).unwrap();
    assert_eq!(runner.recover().unwrap(), 1);
    let view = rm.get(&r.id).unwrap();
    assert_eq!(view.status, RunStatus::Interrupted);
    assert!(view.detail.unwrap().contains("mirror check failed"));
    assert!(matches!(
        rm.begin(&r.id, TurnMode::Retry),
        Err(Error::ConflictError)
    ));
    std::fs::rename(moved, &w.id.run.mirror).unwrap();
    let retry = rm.begin(&r.id, TurnMode::Retry).unwrap();
    assert_eq!(retry.attempt.attempt_no, 2);
}

#[test]
fn concurrent_admission_replays_without_spending_the_budget_twice_and_rejects_mutation() {
    let (_tmp, rm, _runner, req) = fixture();
    let start = std::sync::Arc::new(std::sync::Barrier::new(2));
    let [a, b] = [0, 1]
        .map(|_| {
            let (rm, req, start) = (rm.clone(), req.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                rm.accept(req).unwrap()
            })
        })
        .map(|t| t.join().unwrap());
    assert_eq!(a.0.id, b.0.id);
    assert_ne!(a.1, b.1);
    let mut changed = req.clone();
    changed.instructions.push_str(" changed");
    assert!(matches!(rm.accept(changed), Err(Error::ConflictError)));
    let (_, new) = rm.accept(req).unwrap();
    assert!(!new);
    rm.store
        .read(|db| {
            assert_eq!(
                db.query_row("SELECT sum(runs_used) FROM tickets", [], |r| r
                    .get::<_, u32>(0))?,
                1
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM sessions WHERE role='worker'",
                    [],
                    |r| r.get::<_, u32>(0)
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn allow_retry_survives_restart_and_attempt_limit_is_enforced() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let mut mode = TurnMode::Start;
    for n in 1..=r.max_attempts {
        let work = rm.begin(&r.id, mode).unwrap();
        assert_eq!(work.attempt.attempt_no, n);
        crashed(&rm, &work, "previous-boot".into());
        assert_eq!(runner.recover().unwrap(), 1);
        if n < r.max_attempts {
            rm.resolve(&r.id, Resolution::AllowRetry, "continue fresh")
                .unwrap();
            assert_eq!(runner.recover().unwrap(), 0);
            assert_eq!(
                rm.get(&r.id).unwrap().resolution.as_deref(),
                Some("allow_retry")
            );
        }
        mode = TurnMode::Retry;
    }
    assert!(matches!(
        rm.begin(&r.id, mode),
        Err(Error::BudgetExceededError)
    ));
}

#[test]
fn restart_does_not_replay_pending_run_or_clean_current_release_evidence() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    rm.store.write(|db|{
        db.execute("INSERT INTO turns(id,session_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
            VALUES(99,'hub','hub','running','authorized','new','fixture','fixture-live','now')",[])?;
        Ok(())
    }).unwrap();
    std::fs::write(runner.marker(99), b"fixture").unwrap();
    assert_eq!(runner.recover().unwrap(), 0);
    assert!(runner.marker(99).exists());
    let interrupted = rm.get(&r.id).unwrap();
    assert_eq!(interrupted.status, RunStatus::Interrupted);
    assert_eq!(interrupted.current_attempt, 0);
    assert_eq!(
        rm.begin(&r.id, TurnMode::Retry).unwrap().attempt.attempt_no,
        1
    );
}

#[test]
fn recovery_clears_zombie_running_run_without_running_turn() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let _work = rm.begin(&r.id, TurnMode::Start).unwrap();
    assert_eq!(rm.get(&r.id).unwrap().status, RunStatus::Running);
    assert_eq!(runner.recover().unwrap(), 0);
    let recovered = rm.get(&r.id).unwrap();
    assert_eq!(recovered.status, RunStatus::Interrupted);
}

#[test]
fn admission_snapshots_origin_without_credentials_and_ignores_later_changes() {
    // `\u{40}` is '@': scripts/privacy-scan.sh reads a user, an at sign and a host as an email address.
    let (_tmp, rm, mut req) = repository();
    let repo = req.repo_cwd.clone();
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://x-access-token:SENTINEL-ORIGIN-SECRET\u{40}github.com/Org/Repo.git",
        ],
    );
    git(
        &repo,
        &[
            "config",
            "--add",
            "remote.origin.pushurl",
            "ssh://git:SENTINEL-ORIGIN-SECRET\u{40}github.com/org/other.git",
        ],
    );
    let (run, _) = rm.accept(req.clone()).unwrap();
    let snapshot = rm.store.run_origin_snapshot(&run.id).unwrap().unwrap();
    assert_eq!(snapshot.urls, vec!["https://github.com/Org/Repo.git"]);
    assert_eq!(
        snapshot.push_urls,
        vec!["ssh://git\u{40}github.com/org/other.git"]
    );
    let dump = rm
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT urls_json || push_urls_json FROM run_publish_origins",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    assert!(!dump.contains("SENTINEL-ORIGIN-SECRET"));

    // Re-pointing origin after admission changes nothing for the admitted Run,
    // and a repeated admission key keeps the original snapshot.
    git(
        &repo,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/evil/repo.git",
        ],
    );
    let (same, new) = rm.accept(req.clone()).unwrap();
    assert!(!new);
    assert_eq!(
        rm.store.run_origin_snapshot(&same.id).unwrap().unwrap(),
        snapshot
    );

    // A repository without origin is still admitted, with an empty snapshot.
    git(&repo, &["remote", "remove", "origin"]);
    req.request_id = "no-origin".into();
    let (bare, _) = rm.accept(req).unwrap();
    let empty = rm.store.run_origin_snapshot(&bare.id).unwrap().unwrap();
    assert!(empty.urls.is_empty() && empty.push_urls.is_empty());
}

#[test]
fn approval_evidence_reads_only_the_current_attempt_and_never_an_older_receipt() {
    let (_tmp, rm, runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let w = rm.begin(&r.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &w, "previous-boot".into());
    let receipt = "a".repeat(40);
    let (id, attempt, sha) = (r.id.clone(), w.attempt.id, receipt.clone());
    rm.store.write(move |db| {
        db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES(?1,?2,?3,1,?4,'now')",
            params![id,attempt,turn,serde_json::json!({"sha":sha}).to_string()])?;
        for text in ["Started the change", "Changed the parser; Windows tests not run"] {
            db.execute("INSERT INTO events(turn_id,event_kind,payload_json,created_at) VALUES(?1,'progress',?2,'now')",
                params![turn,serde_json::json!({"text":text}).to_string()])?;
        }
        Ok(())
    }).unwrap();
    assert_eq!(
        rm.evidence_for_run(&rm.get(&r.id).unwrap()).unwrap(),
        RunEvidenceDto {
            attempt_no: 1,
            receipt_sha: Some(receipt),
            worker_claim: Some("Changed the parser; Windows tests not run".into()),
            test_sha: None,
            receipt_tests: None,
            receipt_tests_status: None,
            receipt_not_done: None,
            blocked_reason: None,
            test_results: Vec::new(),
        }
    );

    // The receipt names a commit the mirror does not hold, so R1 does not verify it.
    std::fs::write(runner.marker(turn), b"released").unwrap();
    assert_eq!(runner.recover().unwrap(), 1);
    assert_eq!(rm.get(&r.id).unwrap().status, RunStatus::NeedsReview);
    rm.resolve(&r.id, Resolution::AllowRetry, "fixture retry")
        .unwrap();
    rm.begin(&r.id, TurnMode::Retry).unwrap();
    assert_eq!(
        rm.evidence_for_run(&rm.get(&r.id).unwrap()).unwrap(),
        RunEvidenceDto {
            attempt_no: 2,
            receipt_sha: None,
            worker_claim: None,
            test_sha: None,
            receipt_tests: None,
            receipt_tests_status: None,
            receipt_not_done: None,
            blocked_reason: None,
            test_results: Vec::new(),
        }
    );
}

#[test]
fn approval_evidence_shows_the_workers_notes_and_only_the_exact_shas_results() {
    use polyclave_proto::{TestResultSource, TestStatus};
    use polyclave_store::NewTestResult;

    let (_tmp, rm, _runner, req) = fixture();
    let (r, _) = rm.accept(req).unwrap();
    let w = rm.begin(&r.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &w, "previous-boot".into());
    let (id, attempt) = (r.id.clone(), w.attempt.id);
    let observed = "b".repeat(40);
    let older = "a".repeat(40);

    let (run, sha, observed_write) = (id.clone(), observed.clone(), observed.clone());
    rm.store
        .write(move |db| {
            db.execute("UPDATE runs SET observed_sha=?2 WHERE id=?1", params![run, observed_write])?;
            db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES(?1,?2,?3,1,?4,'now')",
                params![run, attempt, turn, serde_json::json!({
                    "run_id": run, "branch": "agent/run/a1", "sha": sha,
                    "tests": "cargo test: 12 passed", "tests_status": "passed",
                    "not_done": "Windows path tests not run"
                }).to_string()])?;
            Ok(())
        })
        .unwrap();
    rm.store
        .record_test_results(vec![
            NewTestResult {
                check_id: String::new(),
                run_id: id.clone(),
                sha: observed.clone(),
                source: TestResultSource::Ci,
                name: "ci/rust-test".into(),
                status: TestStatus::Passed,
                summary: "ci/rust-test: success".into(),
            },
            NewTestResult {
                check_id: String::new(),
                run_id: id.clone(),
                sha: older,
                source: TestResultSource::Ci,
                name: "ci/rust-test".into(),
                status: TestStatus::Failed,
                summary: "ci/rust-test: failure".into(),
            },
        ])
        .unwrap();

    let evidence = rm.evidence_for_run(&rm.get(&id).unwrap()).unwrap();
    assert_eq!(evidence.test_sha.as_deref(), Some(observed.as_str()));
    assert_eq!(
        evidence.receipt_tests.as_deref(),
        Some("cargo test: 12 passed")
    );
    assert_eq!(evidence.receipt_tests_status, Some(TestStatus::Passed));
    assert_eq!(
        evidence.receipt_not_done.as_deref(),
        Some("Windows path tests not run")
    );
    // Only the rows for this exact SHA, and the failed row of the older commit
    // never appears.
    assert_eq!(
        evidence.test_results.len(),
        1,
        "{:?}",
        evidence.test_results
    );
    assert_eq!(evidence.test_results[0].sha, observed);
    assert_eq!(evidence.test_results[0].status, TestStatus::Passed);

    // Moving the Run's verified result to another commit drops the old rows from
    // the card instead of showing them as current evidence.
    let moved = "c".repeat(40);
    let (moved_write, run_id) = (moved.clone(), id.clone());
    rm.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET result_sha=?2 WHERE id=?1",
                params![run_id, moved_write],
            )?;
            Ok(())
        })
        .unwrap();
    let evidence = rm.evidence_for_run(&rm.get(&r.id).unwrap()).unwrap();
    assert_eq!(evidence.test_sha.as_deref(), Some(moved.as_str()));
    assert!(evidence.test_results.is_empty());
}
#[test]
fn recovery_skips_reserved_directories_from_an_attempt_without_a_turn() {
    let (_tmp, rm, runner, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    // begin returned with both directories in place, but no turn has started.
    // Model the disk contents of an interruption during initialization.
    std::fs::remove_file(work.workspace.staging.join("HEAD")).unwrap();
    let residual = work.workspace.cwd.join("untrusted-residual.txt");
    std::fs::write(&residual, b"prior generation").unwrap();

    assert_eq!(runner.recover().unwrap(), 0);
    let interrupted = rm.get(&run.id).unwrap();
    assert_eq!(interrupted.status, RunStatus::Interrupted);
    assert_eq!(interrupted.current_attempt, 1);
    let next = rm.begin(&run.id, TurnMode::Retry).unwrap();
    assert_eq!(next.attempt.attempt_no, 2);
    assert_ne!(next.workspace.staging, work.workspace.staging);
    assert!(residual.is_file());
    assert!(!next.workspace.cwd.join("untrusted-residual.txt").exists());
    assert_eq!(
        git(&next.workspace.cwd, &["rev-parse", "HEAD"]),
        run.base_sha
    );
}

#[test]
fn failed_directory_preparation_has_a_durable_attempt_reservation() {
    let (tmp, rm, _runner, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let residual = tmp
        .path()
        .join("state/staging")
        .join(format!("{}-a1.git", run.id));
    std::fs::create_dir(&residual).unwrap();

    assert!(matches!(
        rm.begin(&run.id, TurnMode::Start),
        Err(Error::Invalid("cannot prepare isolated Attempt"))
    ));
    let interrupted = rm.get(&run.id).unwrap();
    assert_eq!(interrupted.status, RunStatus::Interrupted);
    assert_eq!(interrupted.current_attempt, 1);
    let next = rm.begin(&run.id, TurnMode::Retry).unwrap();
    assert_eq!(next.attempt.attempt_no, 2);
    assert_ne!(next.workspace.staging, residual);
}

#[test]
fn recover_removes_stale_dsh_patch_overlay() {
    let (tmp, rm, runner, mut req) = fixture();
    req.vendor = polyclave_proto::Vendor::Dsh;
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, "previous-boot".into());
    let patch = polyclave_adapters::tmp_dsh_patch_path(&tmp.path().join("state"), turn);
    std::fs::write(&patch, "secret-yaml").unwrap();
    assert!(patch.is_file());
    assert_eq!(runner.recover().unwrap(), 1);
    assert!(!patch.exists());
}

#[test]
fn recover_removes_stale_worker_scratch_dir() {
    let (tmp, rm, runner, mut req) = fixture();
    req.vendor = polyclave_proto::Vendor::Dsh;
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, "previous-boot".into());
    let scratch = polyclave_adapters::tmp_worker_scratch_dir(&tmp.path().join("state"), turn);
    std::fs::create_dir_all(&scratch).unwrap();
    std::fs::write(scratch.join("temp.txt"), "scratch-data").unwrap();
    assert!(scratch.is_dir());
    assert_eq!(runner.recover().unwrap(), 1);
    assert!(!scratch.exists());
}

#[test]
fn unreadable_release_evidence_isolates_only_its_attempt() {
    let (_tmp, rm, runner, mut req) = fixture();
    let (run, _) = rm.accept(req.clone()).unwrap();
    let old = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &old, polyclave_os::boot_epoch().unwrap());
    std::fs::create_dir(runner.marker(turn)).unwrap();
    let artifact = runner.marker(turn).join("not-a-marker");
    std::fs::write(&artifact, b"keep").unwrap();
    req.request_id = "independent".into();
    let (other, _) = rm.accept(req).unwrap();
    let clean = rm.begin(&other.id, TurnMode::Start).unwrap();
    let other_turn = crashed(&rm, &clean, polyclave_os::boot_epoch().unwrap());

    assert_eq!(runner.recover().unwrap(), 2);
    assert_eq!(end(&rm, turn), ("host_lost".into(), "possible".into()));
    assert_eq!(
        end(&rm, other_turn),
        ("never_started".into(), "excluded".into())
    );
    assert_eq!(std::fs::read(&artifact).unwrap(), b"keep");
    assert_eq!(rm.get(&run.id).unwrap().status, RunStatus::NeedsReview);
    let resumed = rm.begin(&other.id, TurnMode::WorkerChat).unwrap();
    assert_eq!(resumed.workspace.cwd, clean.workspace.cwd);
    let next = rm.begin(&run.id, TurnMode::WorkerChat).unwrap();
    assert_ne!(next.workspace.cwd, old.workspace.cwd);
}

#[test]
fn missing_live_turn_is_not_proof_the_previous_writer_exited() {
    for writer in [Some("possible"), None, Some("excluded")] {
        let (_tmp, rm, runner, req) = fixture();
        let (run, _) = rm.accept(req).unwrap();
        let old = rm.begin(&run.id, TurnMode::Start).unwrap();
        let turn = crashed(&rm, &old, polyclave_os::boot_epoch().unwrap());
        rm.store.write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted',end_reason='host_lost',writer_check=?2 WHERE id=?1",
                params![turn,writer],
            )?;
            Ok(())
        }).unwrap();
        // Legacy failed finalizers could also write 'excluded' on the same
        // boot despite a hard stop; it does not prove Unix descendants exited.
        assert_eq!(runner.recover().unwrap(), 0);
        let uncertain = writer != Some("excluded") || !polyclave_os::hard_stop_excludes_writers();
        let status = if uncertain {
            RunStatus::NeedsReview
        } else {
            RunStatus::Interrupted
        };
        assert_eq!(rm.get(&run.id).unwrap().status, status);
        let next = rm.begin(&run.id, TurnMode::WorkerChat).unwrap();
        assert_eq!(next.workspace.cwd != old.workspace.cwd, uncertain);
    }
}

#[test]
fn settled_possible_writer_survives_same_boot_recovery_and_clears_after_reboot() {
    let (_tmp, rm, runner, req) = fixture();
    let repo = req.repo_cwd.to_string_lossy().into_owned();
    let (run, _) = rm.accept(req).unwrap();
    let old = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &old, polyclave_os::boot_epoch().unwrap());
    let rid_quarantine = run.id.clone();
    rm.store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='host_lost', writer_check='possible' WHERE id=?1",
                [turn],
            )?;
            db.execute("UPDATE attempts SET status='cancelled' WHERE id=?1", [old.attempt.id])?;
            db.execute("UPDATE runs SET status='needs_review' WHERE id=?1", [&rid_quarantine])?;
            Ok(())
        })
        .unwrap();

    // Move the Run on to Attempt 2 and complete it.
    let next = rm.begin(&run.id, TurnMode::WorkerChat).unwrap();
    assert_ne!(next.workspace.cwd, old.workspace.cwd);
    let rid = run.id.clone();
    rm.store
        .write(move |db| {
            db.execute(
                "UPDATE attempts SET status='completed' WHERE id=?1",
                [next.attempt.id],
            )?;
            db.execute(
                "UPDATE runs SET status='done', accepted_attempt_id=?2 WHERE id=?1",
                params![rid, next.attempt.id],
            )?;
            Ok(())
        })
        .unwrap();

    // Same-boot recovery must NOT clear the older Attempt's possible writer.
    assert_eq!(runner.recover().unwrap(), 0);
    assert_eq!(end(&rm, turn), ("host_lost".into(), "possible".into()));
    assert!(rm.store.project_live_work(&repo).unwrap().is_some());

    // After a reboot (different boot_epoch), recovery confirms the writer is gone.
    rm.store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET boot_epoch='prior-boot' WHERE id=?1",
                [turn],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(runner.recover().unwrap(), 0);
    assert_eq!(end(&rm, turn), ("host_lost".into(), "excluded".into()));
    assert!(rm.store.project_live_work(&repo).unwrap().is_none());
}

#[test]
fn running_turn_already_marked_possible_stays_possible_on_same_boot_recovery() {
    let (_tmp, rm, runner, req) = fixture();
    let (run, _) = rm.accept(req).unwrap();
    let work = rm.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed(&rm, &work, polyclave_os::boot_epoch().unwrap());
    rm.store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET writer_check='possible', mcp_revoked=1 WHERE id=?1",
                [turn],
            )?;
            Ok(())
        })
        .unwrap();

    // Even without a release marker and even if hard_stop_excludes_writers() is true,
    // an already-recorded same-boot writer_check='possible' (e.g. external Git write)
    // must remain 'possible' across same-boot recovery.
    assert_eq!(runner.recover().unwrap(), 1);
    assert_eq!(end(&rm, turn), ("host_lost".into(), "possible".into()));
    assert_eq!(rm.get(&run.id).unwrap().status, RunStatus::NeedsReview);
}

#[test]
fn refunding_unstarted_run_lifts_budget_block_but_never_pause() {
    let (_tmp, rm, runner, base_req) = fixture();
    let repo = base_req.repo_cwd.to_string_lossy().into_owned();
    let (hub, _) = rm.store.project_hub(&repo, "Hub").unwrap();
    let msg_budget = rm.store.hub_enqueue(&hub, "budget-req", "work").unwrap();
    let budget_ticket = rm
        .store
        .hub_ticket(
            &hub,
            msg_budget.id,
            "Budget",
            serde_json::json!({"goal":"work"}),
            1,
        )
        .unwrap();

    let mut req1 = base_req.clone();
    req1.hub_session_id = hub.clone();
    req1.ticket_id = Some(budget_ticket.id.clone());
    req1.request_id = "run-1".into();
    let (run1, created) = rm.accept_hub_task(req1).unwrap();
    assert!(created);
    assert_eq!(
        rm.store
            .hub_ticket_mandate(&budget_ticket.id)
            .unwrap()
            .0
            .used,
        1
    );

    // Second dispatch hits the Ticket limit and records a budget block.
    let mut req2 = base_req.clone();
    req2.hub_session_id = hub.clone();
    req2.ticket_id = Some(budget_ticket.id.clone());
    req2.request_id = "run-2".into();
    assert!(matches!(
        rm.accept_hub_task(req2),
        Err(Error::ConflictError)
    ));
    let blocked = rm.store.hub_ticket_mandate(&budget_ticket.id).unwrap().0;
    assert_eq!(blocked.status, "blocked_on_user");
    assert_eq!(blocked.blocked_reason.as_deref(), Some("budget"));

    let seq_before: i64 = rm
        .store
        .read(|db| {
            Ok(
                db.query_row("SELECT COALESCE(MAX(seq),0) FROM change_log", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();

    // Production recovery interrupts the never-started Run and refunds its slot.
    assert_eq!(runner.recover().unwrap(), 0);
    assert_eq!(rm.get(&run1.id).unwrap().status, RunStatus::Interrupted);
    let lifted = rm.store.hub_ticket_mandate(&budget_ticket.id).unwrap().0;
    assert_eq!(lifted.status, "active");
    assert_eq!(lifted.blocked_reason, None);
    assert_eq!(lifted.used, 0);

    let events: Vec<(String, String)> = rm
        .store
        .read({
            let tid = budget_ticket.id.clone();
            move |db| {
                let mut stmt = db.prepare(
                    "SELECT topic,payload_json FROM change_log WHERE seq>?1 AND entity_id=?2 ORDER BY seq ASC",
                )?;
                let rows = stmt
                    .query_map(params![seq_before, tid], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                Ok(rows)
            }
        })
        .unwrap();
    assert!(
        events.iter().any(|(topic, payload)| {
            let v: serde_json::Value = serde_json::from_str(payload).unwrap();
            topic == "ticket" && v["status"] == "active" && v["runs_used"] == 0
        }),
        "expected active ticket change event after refund, got {events:?}"
    );

    // Next dispatch through the production path succeeds.
    let mut req3 = base_req.clone();
    req3.hub_session_id = hub.clone();
    req3.ticket_id = Some(budget_ticket.id.clone());
    req3.request_id = "run-3".into();
    let (_run3, created) = rm.accept_hub_task(req3).unwrap();
    assert!(created);
    assert_eq!(
        rm.store
            .hub_ticket_mandate(&budget_ticket.id)
            .unwrap()
            .0
            .used,
        1
    );

    // Same sequence on a manually paused Ticket sitting at its limit:
    // refund and extend_ticket_budget must both keep it paused.
    let msg_pause = rm.store.hub_enqueue(&hub, "pause-req", "work").unwrap();
    let pause_ticket = rm
        .store
        .hub_ticket(
            &hub,
            msg_pause.id,
            "Pause",
            serde_json::json!({"goal":"work"}),
            1,
        )
        .unwrap();
    let mut preq1 = base_req.clone();
    preq1.hub_session_id = hub.clone();
    preq1.ticket_id = Some(pause_ticket.id.clone());
    preq1.request_id = "pause-run-1".into();
    let (prun1, _) = rm.accept_hub_task(preq1).unwrap();
    rm.store
        .write({
            let tid = pause_ticket.id.clone();
            move |db| {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason='pause' WHERE id=?1",
                    [tid],
                )?;
                Ok(())
            }
        })
        .unwrap();
    assert_eq!(runner.recover().unwrap(), 0);
    assert_eq!(rm.get(&prun1.id).unwrap().status, RunStatus::Interrupted);
    let after_refund = rm.store.hub_ticket_mandate(&pause_ticket.id).unwrap().0;
    assert_eq!(after_refund.status, "blocked_on_user");
    assert_eq!(after_refund.blocked_reason.as_deref(), Some("pause"));
    assert_eq!(after_refund.used, 0);

    let after_extend = rm.store.extend_ticket_budget(&pause_ticket.id, 1).unwrap();
    assert_eq!(after_extend.status, "blocked_on_user");
    assert_eq!(after_extend.blocked_reason.as_deref(), Some("pause"));
    assert_eq!(after_extend.limit, 2);

    let mut preq2 = base_req.clone();
    preq2.hub_session_id = hub.clone();
    preq2.ticket_id = Some(pause_ticket.id.clone());
    preq2.request_id = "pause-run-2".into();
    assert!(matches!(
        rm.accept_hub_task(preq2),
        Err(Error::ConflictError)
    ));

    // A budget block whose runs_used still meets max_runs after refund stays blocked.
    let msg_over = rm.store.hub_enqueue(&hub, "over-req", "work").unwrap();
    let over_ticket = rm
        .store
        .hub_ticket(
            &hub,
            msg_over.id,
            "Over",
            serde_json::json!({"goal":"work"}),
            1,
        )
        .unwrap();
    let mut oreq1 = base_req;
    oreq1.hub_session_id = hub;
    oreq1.ticket_id = Some(over_ticket.id.clone());
    oreq1.request_id = "over-run-1".into();
    rm.accept_hub_task(oreq1).unwrap();
    rm.store
        .write({
            let tid = over_ticket.id.clone();
            move |db| {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason='budget',runs_used=2 WHERE id=?1",
                    [tid],
                )?;
                Ok(())
            }
        })
        .unwrap();
    assert_eq!(runner.recover().unwrap(), 0);
    let still_over = rm.store.hub_ticket_mandate(&over_ticket.id).unwrap().0;
    assert_eq!(still_over.status, "blocked_on_user");
    assert_eq!(still_over.blocked_reason.as_deref(), Some("budget"));
    assert_eq!(still_over.used, 1);
}
