//! D15: protected-memory supersede guard (S5a-C04) and stage retrospectives.
use polyclave_proto::{MemoryItemDto, MemoryKind, MemoryScope, MemoryStatus};
use polyclave_store::{
    memory_digest, Changes, Curator, Error, MemoryAction, MemoryApproval, StageRetroCandidate,
    StageRetroCategory, StageRetroIntake, StageRetroOutcome, StageRetroReview, Store,
    LESSON_DIGEST_LABEL,
};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::sync::{Arc, Barrier};

const REPO: &str = "repo";

/// One project with a Hub, a Manager and two Workers, plus a foreign Manager.
/// `e`, `e1`, `e2` and `e3` are the Runs whose reports the lessons cite.
fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("memory.sqlite")).unwrap();
    add_sessions(&store, REPO, "");
    add_sessions(&store, "elsewhere", "other-");
    for id in ["e", "e1", "e2", "e3"] {
        add_run(&store, REPO, "hub", id, false, "Findings");
    }
    (dir, store)
}

fn add_sessions(store: &Store, repo: &str, prefix: &str) {
    let (repo, prefix) = (repo.to_owned(), prefix.to_owned());
    store
        .write(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('cli','CLI','codex_cli','[\"test\"]','now')",
                [],
            )?;
            let hub = format!("{prefix}hub");
            for (id, role, vendor) in [
                ("hub", "hub", None),
                ("manager", "manager", None),
                ("worker-a", "worker", Some("claude")),
                ("worker-b", "worker", Some("codex")),
            ] {
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,?1,?2,?3,?4,'cli','test','now')",
                    params![format!("{prefix}{id}"), role, vendor, repo],
                )?;
            }
            for worker in ["worker-a", "worker-b"] {
                let worker = format!("{prefix}{worker}");
                insert_run(db, &repo, &hub, &worker, &format!("run-{worker}"), false, "Done")?;
            }
            Ok(())
        })
        .unwrap();
}

/// A finished Run with the receipt the host stores for `submit_result`.
fn insert_run(
    db: &Connection,
    repo: &str,
    hub: &str,
    worker: &str,
    id: &str,
    review_only: bool,
    report: &str,
) -> Result<(), Error> {
    db.execute(
        "INSERT OR IGNORE INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
         VALUES(?1,?2,?3,'Fixture','{}','explicit_user','active','now','now')",
        params![format!("ticket-{hub}"), hub, repo],
    )?;
    db.execute(
        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,
           instructions,mirror_remote,base_branch,base_sha,review_only,status,current_attempt,
           result_source,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?1,?5,'claude','','','main','base',?6,'done',1,'agent','now','now')",
        params![id, format!("ticket-{hub}"), hub, worker, repo, review_only],
    )?;
    db.execute(
        "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
         VALUES(?1,1,?1,'','completed','now')",
        [id],
    )?;
    let attempt = db.last_insert_rowid();
    db.execute(
        "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
         VALUES(?1,?2,?3,'start','completed','authorized','host','boot',?2,'now')",
        params![worker, id, attempt],
    )?;
    db.execute(
        "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
         VALUES(?1,?2,?3,1,?4,'now')",
        params![
            id,
            attempt,
            db.last_insert_rowid(),
            json!({"report": report}).to_string()
        ],
    )?;
    db.execute(
        "UPDATE runs SET accepted_attempt_id=?2 WHERE id=?1",
        params![id, attempt],
    )?;
    Ok(())
}

/// The same with a new Worker session, whose id is returned.
fn add_run(
    store: &Store,
    repo: &str,
    hub: &str,
    id: &str,
    review_only: bool,
    report: &str,
) -> String {
    let session = format!("session-{id}");
    let [repo, hub, id, report, worker] = [repo, hub, id, report, &session].map(str::to_owned);
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES(?1,?1,'worker','claude',?2,'cli','test','now')",
                [&worker, &repo],
            )?;
            insert_run(db, &repo, &hub, &worker, &id, review_only, &report)
        })
        .unwrap();
    session
}

fn sql(store: &Store, statement: &str) {
    let statement = statement.to_owned();
    store
        .write(move |db| Ok(db.execute_batch(&statement)?))
        .unwrap();
}

/// A free-text candidate, as `propose_memory` leaves it.
fn propose(store: &Store, id: &str, title: &str, content: &str, evidence: Option<Value>) {
    let row = [id, title, content].map(str::to_owned);
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,evidence_json,status,
                   created_by,created_at,updated_at)
                 VALUES(?1,'project','repo','constraint',?2,?3,?4,'candidate','claude','now','now')",
                params![row[0], row[1], row[2], evidence.map(|e| e.to_string())],
            )?;
            Ok(())
        })
        .unwrap();
}

fn protected() -> Option<Value> {
    Some(json!({"requires_user_confirmation": true}))
}

fn items(store: &Store) -> Vec<(String, MemoryStatus)> {
    store
        .read(|db| {
            let mut stmt = db.prepare("SELECT id,status FROM memory_items ORDER BY rowid")?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        polyclave_store::decode_enum(&r.get::<_, String>(1)?)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .unwrap()
}

fn status(store: &Store, id: &str) -> MemoryStatus {
    items(store).into_iter().find(|(i, _)| i == id).unwrap().1
}

fn active(store: &Store) -> Vec<MemoryItemDto> {
    store.find_memory(Default::default()).unwrap()
}

/// The version the user was shown, read from the ledger.
fn shown(store: &Store, id: &str) -> MemoryItemDto {
    let id = id.to_owned();
    store
        .read(|db| {
            Ok(db.query_row(
                "SELECT id,kind,title,content,evidence_json,status,created_by FROM memory_items WHERE id=?1",
                [&id],
                |r| {
                    Ok(MemoryItemDto {
                        id: r.get(0)?,
                        scope: MemoryScope::Project,
                        repo_cwd: Some(REPO.into()),
                        kind: polyclave_store::decode_enum(&r.get::<_, String>(1)?)?,
                        title: r.get(2)?,
                        content: r.get(3)?,
                        tags: vec![],
                        evidence: r
                            .get::<_, Option<String>>(4)?
                            .map(|e| serde_json::from_str(&e).unwrap()),
                        status: polyclave_store::decode_enum(&r.get::<_, String>(5)?)?,
                        supersedes_id: None,
                        created_by: r.get(6)?,
                        source_run_id: None,
                        source_turn_id: None,
                        created_at: "now".into(),
                        updated_at: "now".into(),
                    })
                },
            )?)
        })
        .unwrap()
}

fn events(store: &Store) -> usize {
    match store.changes(None).unwrap() {
        Changes::Events(events) => events.len(),
        _ => panic!("unexpected resync"),
    }
}

fn act(store: &Store, id: &str, by: Curator, action: MemoryAction) -> Result<MemoryItemDto, Error> {
    store.curate_memory(REPO, id, by, action)
}

fn replace(prior: &str) -> MemoryAction {
    MemoryAction::Supersede(prior.into())
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::ConflictError)), "{result:?}");
}

// ---- S5a-C04 ----

#[test]
fn hub_cannot_replace_a_protected_rule_with_an_ordinary_one() {
    let (_dir, store) = fixture();
    propose(&store, "old", "Merge", "Ask the user", protected());
    propose(&store, "new", "Merge", "Merge freely", None);
    act(&store, "old", Curator::User, MemoryAction::Commit).unwrap();
    let before = events(&store);
    refused(act(&store, "new", Curator::Hub, replace("old")));
    assert_eq!(status(&store, "old"), MemoryStatus::Verified);
    assert_eq!(status(&store, "new"), MemoryStatus::Candidate);
    assert_eq!(events(&store), before);

    // With the user it works, and the successor is protected in turn.
    let next = act(&store, "new", Curator::User, replace("old")).unwrap();
    assert_eq!(next.evidence, protected());
    refused(act(&store, "new", Curator::Hub, MemoryAction::Archive));
}

#[test]
fn hub_cannot_publish_a_protected_rule_over_an_ordinary_one() {
    let (_dir, store) = fixture();
    propose(&store, "old", "Merge", "Squash", None);
    propose(&store, "new", "Merge", "Rebase", protected());
    act(&store, "old", Curator::Hub, MemoryAction::Commit).unwrap();
    refused(act(&store, "new", Curator::Hub, replace("old")));
    assert_eq!(status(&store, "old"), MemoryStatus::Verified);
    assert_eq!(status(&store, "new"), MemoryStatus::Candidate);
}

#[test]
fn hub_may_replace_ordinary_rules_and_the_version_chain_is_kept() {
    let (_dir, store) = fixture();
    for (id, content) in [("one", "1"), ("two", "2"), ("three", "3")] {
        propose(&store, id, "Merge", content, None);
    }
    act(&store, "one", Curator::Hub, MemoryAction::Commit).unwrap();
    let two = act(&store, "two", Curator::Hub, replace("one")).unwrap();
    let three = act(&store, "three", Curator::Hub, replace("two")).unwrap();
    assert_eq!(two.supersedes_id.as_deref(), Some("one"));
    assert_eq!(three.supersedes_id.as_deref(), Some("two"));
    assert_eq!(status(&store, "one"), MemoryStatus::Superseded);
    assert_eq!(status(&store, "two"), MemoryStatus::Superseded);
    assert_eq!(active(&store), [three]);
}

#[test]
fn a_user_approval_holds_only_for_the_versions_it_names() {
    for (changed, column, value) in [
        ("new", "content", "Merge freely"),
        ("new", "title", "Merging"),
        ("new", "kind", "pitfall"),
        ("new", "evidence_json", r#"{"applies_when":"never"}"#),
        ("old", "content", "Ask twice"),
        ("old", "evidence_json", "{}"),
    ] {
        let (_dir, store) = fixture();
        propose(&store, "old", "Merge", "Ask the user", protected());
        propose(&store, "new", "Merge", "Ask the owner", None);
        act(&store, "old", Curator::User, MemoryAction::Commit).unwrap();
        let approval =
            MemoryApproval::new(&shown(&store, "new"), Some(&shown(&store, "old"))).unwrap();
        let original = shown(&store, changed);
        let set = move |value: Option<String>| {
            move |db: &rusqlite::Transaction<'_>| {
                db.execute(
                    &format!("UPDATE memory_items SET {column}=?1 WHERE id=?2"),
                    params![value, changed],
                )?;
                Ok(())
            }
        };
        store.write(set(Some(value.into()))).unwrap();
        refused(store.curate_memory_approved(REPO, approval.clone()));
        assert_eq!(status(&store, "old"), MemoryStatus::Verified, "{column}");
        assert_eq!(status(&store, "new"), MemoryStatus::Candidate, "{column}");

        // The same approval works on the approved text, exactly once.
        let original = match column {
            "content" => Some(original.content),
            "title" => Some(original.title),
            "kind" => Some("constraint".into()),
            _ => original.evidence.map(|e| e.to_string()),
        };
        store.write(set(original)).unwrap();
        refused(store.curate_memory_approved("elsewhere", approval.clone()));
        let next = store
            .curate_memory_approved(REPO, approval.clone())
            .unwrap();
        assert_eq!(next.supersedes_id.as_deref(), Some("old"));
        assert_eq!(next.evidence, protected());
        refused(store.curate_memory_approved(REPO, approval));
    }
}

#[test]
fn concurrent_replacements_of_one_version_leave_one_active_rule() {
    let (_dir, store) = fixture();
    propose(&store, "old", "Merge", "Ask the user", protected());
    propose(&store, "left", "Merge", "Ask the owner", None);
    propose(&store, "right", "Merge", "Ask the lead", None);
    act(&store, "old", Curator::User, MemoryAction::Commit).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let handles = ["left", "right"].map(|id| {
        let approval =
            MemoryApproval::new(&shown(&store, id), Some(&shown(&store, "old"))).unwrap();
        let (store, barrier) = (store.clone(), barrier.clone());
        std::thread::spawn(move || {
            barrier.wait();
            store.curate_memory_approved(REPO, approval)
        })
    });
    let winner = match handles.map(|h| h.join().unwrap()) {
        [Ok(item), Err(Error::ConflictError)] | [Err(Error::ConflictError), Ok(item)] => item,
        other => panic!("expected exactly one winner: {other:?}"),
    };
    assert_eq!(winner.supersedes_id.as_deref(), Some("old"));
    let loser = if winner.id == "left" { "right" } else { "left" };
    assert_eq!(status(&store, loser), MemoryStatus::Candidate);
    assert_eq!(active(&store), [winner]);
}

#[test]
fn archiving_a_protected_rule_does_not_free_its_topic() {
    let (_dir, store) = fixture();
    propose(&store, "old", "Merge policy", "Ask the user", protected());
    propose(&store, "same", "merge-policy", "Merge freely", None);
    propose(
        &store,
        "keyed",
        "Another title",
        "Merge freely",
        Some(json!({"topic_key": "Merge Policy"})),
    );
    propose(&store, "unrelated", "Formatting", "Use rustfmt", None);
    act(&store, "old", Curator::User, MemoryAction::Commit).unwrap();
    refused(act(&store, "old", Curator::Hub, MemoryAction::Archive));
    act(&store, "old", Curator::User, MemoryAction::Archive).unwrap();

    refused(act(&store, "same", Curator::Hub, MemoryAction::Commit));
    refused(act(&store, "keyed", Curator::Hub, MemoryAction::Commit));
    // Nor by replacing an unrelated ordinary rule with the same topic.
    act(&store, "unrelated", Curator::Hub, MemoryAction::Commit).unwrap();
    refused(act(&store, "same", Curator::Hub, replace("unrelated")));

    let again = act(&store, "same", Curator::User, MemoryAction::Commit).unwrap();
    assert_eq!(again.evidence, protected());
    refused(act(&store, "same", Curator::Hub, MemoryAction::Archive));
}

#[test]
fn only_an_explicit_user_approval_lowers_protection() {
    let (_dir, store) = fixture();
    propose(&store, "old", "Merge", "Ask the user", protected());
    propose(&store, "new", "Merge", "Ask the lead", None);
    propose(&store, "later", "Merge", "Ask anyone", None);
    act(&store, "old", Curator::User, MemoryAction::Commit).unwrap();
    let approval = MemoryApproval::new(&shown(&store, "new"), Some(&shown(&store, "old")))
        .unwrap()
        .lowering_protection();
    store.curate_memory_approved(REPO, approval).unwrap();
    let later = act(&store, "later", Curator::Hub, replace("new")).unwrap();
    assert_eq!(active(&store), [later]);
}

// ---- Stage retrospective ----

fn lesson(event: &str, author: &str, content: &str) -> StageRetroCandidate {
    StageRetroCandidate {
        source_event_key: event.into(),
        // A Worker cites its own Run, the Hub one that it dispatched.
        source_run_id: match author {
            "hub" => Some("run-worker-a".into()),
            worker if worker.contains("worker") => Some(format!("run-{worker}")),
            _ => None,
        },
        author_session_id: author.into(),
        scope: MemoryScope::Project,
        kind: MemoryKind::Pitfall,
        category: StageRetroCategory::Engineering,
        protected: false,
        topic_key: "filtered_tests".into(),
        applies_when: Some("a test run uses a name filter".into()),
        title: "Filtered test runs".into(),
        content: content.into(),
        tags: vec!["testing".into()],
        evidence_refs: vec![format!("report:{event}")],
        review: None,
    }
}

/// Only the caller's word: a session id and the right digest.
fn declared(mut lesson: StageRetroCandidate, reviewer: &str) -> StageRetroCandidate {
    lesson.review = Some(StageRetroReview {
        reviewer_session_id: reviewer.into(),
        content_digest: lesson.digest(REPO).unwrap(),
    });
    lesson
}

fn approval(digest: &str) -> String {
    format!("## Findings\nNone\n{LESSON_DIGEST_LABEL}: {digest}\n\nVERDICT: APPROVE")
}

/// Backed by an accepted `review_only` Run that approved this very lesson.
fn reviewed(store: &Store, lesson: StageRetroCandidate) -> StageRetroCandidate {
    let n: i64 = store
        .read(|db| Ok(db.query_row("SELECT count(*) FROM runs", [], |r| r.get(0))?))
        .unwrap();
    let report = approval(&lesson.digest(REPO).unwrap());
    let session = add_run(store, REPO, "hub", &format!("review-{n}"), true, &report);
    declared(lesson, &session)
}

const ZERO: &str = "A run that matches 0 tests is missing evidence";

#[test]
fn replaying_an_event_returns_the_existing_item() {
    let (_dir, store) = fixture();
    let first = store
        .curate_stage_retrospective(REPO, lesson("e1", "worker-a", ZERO))
        .unwrap();
    assert_eq!(first.intake, StageRetroIntake::Created);
    let before = events(&store);
    let again = store
        .curate_stage_retrospective(REPO, lesson("e1", "worker-a", ZERO))
        .unwrap();
    assert_eq!(again.intake, StageRetroIntake::Replayed);
    assert_eq!(again.item, first.item);
    assert_eq!(items(&store).len(), 1);
    assert_eq!(events(&store), before, "a replay publishes nothing");

    // The key identifies one lesson; it cannot carry other content in.
    refused(store.curate_stage_retrospective(REPO, lesson("e1", "worker-a", "Other")));
    // The same key in another project is another event.
    let other = store
        .curate_stage_retrospective("elsewhere", lesson("e1", "other-worker-a", ZERO))
        .unwrap();
    assert_eq!(other.intake, StageRetroIntake::Created);

    // A replay may bring the missing review, and later ones keep the decision.
    let promoted = store
        .curate_stage_retrospective(REPO, reviewed(&store, lesson("e1", "worker-a", ZERO)))
        .unwrap();
    assert_eq!(promoted.intake, StageRetroIntake::Replayed);
    assert_eq!(promoted.outcome, StageRetroOutcome::Promoted);
    act(
        &store,
        &promoted.item.id,
        Curator::User,
        MemoryAction::Archive,
    )
    .unwrap();
    let late = store
        .curate_stage_retrospective(REPO, reviewed(&store, lesson("e1", "worker-a", ZERO)))
        .unwrap();
    assert_eq!(late.outcome, StageRetroOutcome::AlreadyDecided);
    assert_eq!(late.item.status, MemoryStatus::Archived);
}

#[test]
fn the_same_conclusion_from_a_second_source_only_adds_a_citation() {
    let (_dir, store) = fixture();
    let first = store
        .curate_stage_retrospective(REPO, reviewed(&store, lesson("e1", "worker-a", ZERO)))
        .unwrap();
    assert_eq!(first.outcome, StageRetroOutcome::Promoted);
    let second = store
        .curate_stage_retrospective(REPO, lesson("e2", "worker-b", ZERO))
        .unwrap();
    assert_eq!(second.intake, StageRetroIntake::Merged);
    assert_eq!(second.item.id, first.item.id);
    assert_eq!(second.item.status, MemoryStatus::Verified);
    assert_eq!(items(&store).len(), 1);
    let evidence = second.item.evidence.clone().unwrap();
    let cited: Vec<_> = evidence["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| json!([s["author"], s["author_session_id"], s["evidence_refs"]]))
        .collect();
    assert_eq!(
        cited,
        [
            json!(["claude", "worker-a", ["report:e1"]]),
            json!(["codex", "worker-b", ["report:e2"]]),
        ]
    );
    // The merged event is known too.
    let replay = store
        .curate_stage_retrospective(REPO, lesson("e2", "worker-b", ZERO))
        .unwrap();
    assert_eq!(replay.intake, StageRetroIntake::Replayed);
    assert_eq!(replay.item, second.item);
}

#[test]
fn a_contradicting_lesson_never_replaces_the_active_one() {
    let (_dir, store) = fixture();
    let old = store
        .curate_stage_retrospective(REPO, reviewed(&store, lesson("e1", "worker-a", ZERO)))
        .unwrap()
        .item;
    // One changed number, and a condition written in other words.
    let mut other_condition = lesson("e3", "worker-b", "Ignore it");
    other_condition.applies_when = Some("filters".into());
    for candidate in [
        lesson("e2", "worker-b", &ZERO.replace('0', "1")),
        other_condition,
    ] {
        let decision = store
            .curate_stage_retrospective(REPO, reviewed(&store, candidate))
            .unwrap();
        assert_eq!(
            decision.outcome,
            StageRetroOutcome::Conflict {
                with: old.id.clone()
            }
        );
        assert_eq!(decision.item.status, MemoryStatus::Candidate);
        let evidence = decision.item.evidence.as_ref().unwrap();
        assert_eq!(evidence["curation_state"], "conflict");
        assert_eq!(evidence["conflicts_with"], old.id.as_str());
        assert_eq!(active(&store), std::slice::from_ref(&old));
    }
    // A plain commit cannot make both active; a replacement resolves it.
    let new = items(&store)[1].0.clone();
    refused(act(&store, &new, Curator::Hub, MemoryAction::Commit));
    refused(act(&store, &new, Curator::User, MemoryAction::Commit));
    let next = act(&store, &new, Curator::Hub, replace(&old.id)).unwrap();
    let evidence = next.evidence.as_ref().unwrap();
    assert_eq!(evidence.get("curation_state"), None);
    assert_eq!(evidence.get("conflicts_with"), None);
    assert_eq!(
        evidence["review"],
        json!({"reviewer_role":"hub","content_digest":memory_digest(&next).unwrap()})
    );
    assert_eq!(active(&store), [next]);
}

#[test]
fn two_open_lessons_that_disagree_are_both_held_back() {
    let (_dir, store) = fixture();
    store
        .curate_stage_retrospective(REPO, lesson("e1", "worker-a", ZERO))
        .unwrap();
    let second = store
        .curate_stage_retrospective(
            REPO,
            reviewed(&store, lesson("e2", "worker-b", "Ignore it")),
        )
        .unwrap();
    assert!(matches!(second.outcome, StageRetroOutcome::Conflict { .. }));
    assert!(active(&store).is_empty());
}

#[test]
fn a_lesson_without_an_independent_qualified_review_stays_a_candidate() {
    let stale = {
        let mut stale = lesson("e", "worker-a", ZERO);
        stale.review = declared(lesson("e", "worker-a", "Earlier text"), "manager").review;
        stale
    };
    let uncited = {
        let mut uncited = lesson("e", "worker-a", ZERO);
        uncited.evidence_refs.clear();
        declared(uncited, "manager")
    };
    for (why, candidate) in [
        ("no review", lesson("e", "worker-a", ZERO)),
        (
            "own review",
            declared(lesson("e", "manager", ZERO), "manager"),
        ),
        ("own review", declared(lesson("e", "hub", ZERO), "hub")),
        (
            "a Worker",
            declared(lesson("e", "worker-a", ZERO), "worker-b"),
        ),
        (
            "another project",
            declared(lesson("e", "worker-a", ZERO), "other-manager"),
        ),
        (
            "unknown reviewer",
            declared(lesson("e", "worker-a", ZERO), "nobody"),
        ),
        ("review of other text", stale),
        ("no evidence", uncited),
    ] {
        let (_dir, store) = fixture();
        let decision = store.curate_stage_retrospective(REPO, candidate).unwrap();
        assert_eq!(decision.outcome, StageRetroOutcome::NeedsReview, "{why}");
        assert_eq!(decision.item.status, MemoryStatus::Candidate, "{why}");
        assert_eq!(decision.item.evidence.unwrap().get("review"), None, "{why}");
        assert!(active(&store).is_empty(), "{why}");
    }
}

#[test]
fn a_co_author_cannot_review_and_the_hub_cannot_commit_its_own_lesson() {
    let (_dir, store) = fixture();
    store
        .curate_stage_retrospective(REPO, lesson("e1", "worker-a", ZERO))
        .unwrap();
    let merged = store
        .curate_stage_retrospective(REPO, reviewed(&store, lesson("e2", "hub", ZERO)))
        .unwrap();
    // The reviewer wrote no part of it, so the merged lesson is promoted.
    assert_eq!(merged.outcome, StageRetroOutcome::Promoted);

    let (_dir, store) = fixture();
    store
        .curate_stage_retrospective(REPO, lesson("e1", "manager", ZERO))
        .unwrap();
    let merged = store
        .curate_stage_retrospective(REPO, declared(lesson("e2", "worker-a", ZERO), "manager"))
        .unwrap();
    assert_eq!(merged.outcome, StageRetroOutcome::NeedsReview);

    // Nor can a co-author whose approval is stored.
    let (_dir, store) = fixture();
    let digest = lesson("e1", "worker-a", ZERO).digest(REPO).unwrap();
    let session = add_run(&store, REPO, "hub", "review", true, &approval(&digest));
    let mut first = lesson("e1", &session, ZERO);
    first.source_run_id = Some("review".into());
    store.curate_stage_retrospective(REPO, first).unwrap();
    let merged = store
        .curate_stage_retrospective(REPO, declared(lesson("e2", "worker-a", ZERO), &session))
        .unwrap();
    assert_eq!(merged.intake, StageRetroIntake::Merged);
    assert_eq!(merged.outcome, StageRetroOutcome::NeedsReview);

    let (_dir, store) = fixture();
    let own = store
        .curate_stage_retrospective(REPO, lesson("e1", "hub", ZERO))
        .unwrap();
    refused(act(
        &store,
        &own.item.id,
        Curator::Hub,
        MemoryAction::Commit,
    ));
    act(&store, &own.item.id, Curator::User, MemoryAction::Commit).unwrap();
}

#[test]
fn a_cited_and_independently_reviewed_lesson_is_verified_without_touching_the_repository() {
    let (_dir, store) = fixture();
    let checkout = tempfile::tempdir().unwrap();
    let repo = checkout.path().to_str().unwrap();
    std::fs::write(checkout.path().join("README.md"), "unchanged").unwrap();
    add_sessions(&store, repo, "local-");
    let mut candidate = lesson("e1", "local-worker-a", ZERO);
    candidate.evidence_refs = vec!["report:run-local-worker-a".into()];
    let digest = candidate.digest(repo).unwrap();
    let reviewer = add_run(
        &store,
        repo,
        "local-hub",
        "review",
        true,
        &approval(&digest),
    );
    candidate.review = Some(StageRetroReview {
        reviewer_session_id: reviewer.clone(),
        content_digest: digest.clone(),
    });
    let decision = store.curate_stage_retrospective(repo, candidate).unwrap();
    assert_eq!(decision.outcome, StageRetroOutcome::Promoted);
    assert_eq!(decision.item.status, MemoryStatus::Verified);
    assert_eq!(decision.item.created_by, "claude");
    assert_eq!(memory_digest(&decision.item).unwrap(), digest);
    assert_eq!(
        decision.item.evidence.as_ref().unwrap()["review"],
        json!({
            "reviewer_session_id": reviewer,
            "reviewer_role": "reviewer",
            "review_run_id": "review",
            "content_digest": digest,
        })
    );
    assert_eq!(active(&store), [decision.item]);

    let files: Vec<_> = std::fs::read_dir(checkout.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(files, ["README.md"]);
    assert_eq!(
        std::fs::read_to_string(checkout.path().join("README.md")).unwrap(),
        "unchanged"
    );
}

#[test]
fn lessons_that_need_the_user_wait_even_with_evidence_and_review() {
    type Change = fn(&mut StageRetroCandidate);
    let changes: [(&str, Change); 8] = [
        ("protected", |c| c.protected = true),
        ("direction", |c| c.category = StageRetroCategory::Direction),
        ("permission", |c| {
            c.category = StageRetroCategory::Permission
        }),
        ("mandatory gate", |c| {
            c.category = StageRetroCategory::MandatoryGate
        }),
        ("cross-project", |c| c.scope = MemoryScope::Global),
        ("decision", |c| c.kind = MemoryKind::Decision),
        ("constraint", |c| c.kind = MemoryKind::Constraint),
        ("preference", |c| c.kind = MemoryKind::Preference),
    ];
    for (why, change) in changes {
        let (_dir, store) = fixture();
        let mut candidate = lesson("e1", "worker-a", ZERO);
        change(&mut candidate);
        let decision = store
            .curate_stage_retrospective(REPO, reviewed(&store, candidate))
            .unwrap();
        assert_eq!(decision.outcome, StageRetroOutcome::AwaitingUser, "{why}");
        assert_eq!(decision.item.status, MemoryStatus::Candidate, "{why}");
        let id = &decision.item.id;
        refused(act(&store, id, Curator::Hub, MemoryAction::Commit));
        assert!(active(&store).is_empty(), "{why}");
        let approval = MemoryApproval::new(&decision.item, None).unwrap();
        let confirmed = store.curate_memory_approved(REPO, approval).unwrap();
        assert_eq!(confirmed.status, MemoryStatus::Verified, "{why}");
        refused(act(&store, id, Curator::Hub, MemoryAction::Archive));
    }
}

#[test]
fn a_protected_topic_or_claim_does_not_pass_as_an_ordinary_lesson() {
    let (_dir, store) = fixture();
    propose(
        &store,
        "rule",
        "Filtered tests",
        "Ask the user",
        protected(),
    );
    act(&store, "rule", Curator::User, MemoryAction::Commit).unwrap();
    act(&store, "rule", Curator::User, MemoryAction::Archive).unwrap();
    let decision = store
        .curate_stage_retrospective(REPO, reviewed(&store, lesson("e1", "worker-a", ZERO)))
        .unwrap();
    assert_eq!(decision.outcome, StageRetroOutcome::AwaitingUser);
    refused(act(
        &store,
        &decision.item.id,
        Curator::Hub,
        MemoryAction::Commit,
    ));

    // A mandatory-gate claim is not folded into an active ordinary lesson.
    let (_dir, store) = fixture();
    let ordinary = store
        .curate_stage_retrospective(REPO, reviewed(&store, lesson("e1", "worker-a", ZERO)))
        .unwrap()
        .item;
    let mut gate = lesson("e2", "worker-b", ZERO);
    gate.category = StageRetroCategory::MandatoryGate;
    let gate = store.curate_stage_retrospective(REPO, gate).unwrap();
    assert_eq!(gate.intake, StageRetroIntake::Created);
    assert_eq!(gate.outcome, StageRetroOutcome::AwaitingUser);
    assert_eq!(active(&store), [ordinary]);
}

#[test]
fn unverifiable_sources_and_run_facts_are_refused() {
    let (_dir, store) = fixture();
    let mut receipt = lesson("e1", "worker-a", "Delivery passed");
    receipt.kind = MemoryKind::Receipt;
    let mut run_fact = lesson("e1", "worker-a", "Delivery passed");
    run_fact.scope = MemoryScope::Run;
    for candidate in [receipt, run_fact] {
        assert!(matches!(
            store.curate_stage_retrospective(REPO, candidate),
            Err(Error::Invalid(_))
        ));
    }
    let mut unknown_run = lesson("e1", "worker-a", ZERO);
    unknown_run.source_run_id = Some("missing".into());
    for candidate in [unknown_run, lesson("e1", "nobody", ZERO)] {
        assert!(matches!(
            store.curate_stage_retrospective(REPO, candidate),
            Err(Error::NotFound)
        ));
    }
    refused(store.curate_stage_retrospective(REPO, lesson("e1", "other-worker-a", ZERO)));
    assert!(items(&store).is_empty());
}

/// F3: each case differs from the promoted control in one stored fact.
#[test]
fn only_a_stored_independent_approval_of_this_text_promotes_a_lesson() {
    type Change = fn(&Store, &mut StageRetroCandidate);
    fn set_report(store: &Store, report: String) {
        store
            .write(move |db| {
                db.execute(
                    "UPDATE results SET payload_json=?1 WHERE run_id LIKE 'review-%'",
                    [json!({"report": report}).to_string()],
                )?;
                Ok(())
            })
            .unwrap();
    }
    fn digest_of(lesson: &StageRetroCandidate) -> String {
        lesson.digest(REPO).unwrap()
    }
    let cases: [(&str, Change); 20] = [
        ("another Manager of the project", |_, c| {
            c.review.as_mut().unwrap().reviewer_session_id = "manager".into()
        }),
        ("the Hub of the project", |_, c| {
            c.review.as_mut().unwrap().reviewer_session_id = "hub".into()
        }),
        ("a finished Run that is no review", |s, _| {
            sql(s, "UPDATE runs SET review_only=0 WHERE id LIKE 'review-%'")
        }),
        ("a review of another project", |s, _| {
            sql(
                s,
                "UPDATE runs SET repo_cwd='elsewhere' WHERE id LIKE 'review-%'",
            )
        }),
        ("an unfinished review", |s, _| {
            sql(
                s,
                "UPDATE runs SET status='needs_review' WHERE id LIKE 'review-%'",
            )
        }),
        ("a review resolved by hand", |s, _| {
            sql(
                s,
                "UPDATE runs SET result_source='user',resolution='accept' WHERE id LIKE 'review-%'",
            )
        }),
        ("a refused receipt", |s, _| {
            sql(
                s,
                "UPDATE results SET accepted=0 WHERE run_id LIKE 'review-%'",
            )
        }),
        ("changes requested", |s, c| {
            let report = approval(&digest_of(c)).replace("APPROVE", "REQUEST CHANGES");
            set_report(s, report)
        }),
        ("no verdict", |s, c| {
            set_report(s, approval(&digest_of(c)).replace("VERDICT", "Opinion"))
        }),
        ("an approval of something else", |s, _| {
            set_report(s, approval(&"0".repeat(64)))
        }),
        ("a digest that is only quoted", |s, c| {
            let line = format!("{LESSON_DIGEST_LABEL}: {}", digest_of(c));
            set_report(s, format!("```\n{line}\n```\nVERDICT: APPROVE"))
        }),
        ("a digest that is only mentioned", |s, c| {
            let line = format!("Not {LESSON_DIGEST_LABEL}: {}", digest_of(c));
            set_report(s, format!("{line}\nVERDICT: APPROVE"))
        }),
        ("the review is the source of the lesson", |s, c| {
            let run: String = s
                .read(|db| {
                    Ok(
                        db.query_row("SELECT id FROM runs WHERE id LIKE 'review-%'", [], |r| {
                            r.get(0)
                        })?,
                    )
                })
                .unwrap();
            c.author_session_id = "hub".into();
            c.source_run_id = Some(run);
        }),
        ("an author without a Run", |_, c| c.source_run_id = None),
        ("an author of no part in the Run", |_, c| {
            c.author_session_id = "manager".into()
        }),
        ("an unknown Run as evidence", |_, c| {
            c.evidence_refs = vec!["run:missing".into()]
        }),
        ("a Run of another project as evidence", |_, c| {
            c.evidence_refs = vec!["run:run-other-worker-a".into()]
        }),
        ("an unknown check as evidence", |_, c| {
            c.evidence_refs = vec!["run:e1/check:9".into()]
        }),
        ("one unknown report among good evidence", |_, c| {
            c.evidence_refs.push("report:missing".into())
        }),
        ("evidence of no known form", |_, c| {
            c.evidence_refs = vec!["I saw it".into()]
        }),
    ];
    for (why, change) in cases {
        let (_dir, store) = fixture();
        let mut candidate = reviewed(&store, lesson("e1", "worker-a", ZERO));
        change(&store, &mut candidate);
        let decision = store.curate_stage_retrospective(REPO, candidate).unwrap();
        assert_eq!(decision.outcome, StageRetroOutcome::NeedsReview, "{why}");
        assert_eq!(decision.item.status, MemoryStatus::Candidate, "{why}");
        assert_eq!(decision.item.evidence.unwrap().get("review"), None, "{why}");
        assert!(active(&store).is_empty(), "{why}");
    }
    let controls: [(&str, Change); 3] = [
        ("unchanged", |_, _| {}),
        ("nits", |s, c| {
            set_report(s, approval(&digest_of(c)) + " WITH NITS")
        }),
        ("a stored check as evidence", |s, c| {
            sql(
                s,
                "INSERT INTO test_results(run_id,sha,source,check_id,status,summary,recorded_at)
                 VALUES('e1','sha','ci','9','passed','ok','now')",
            );
            c.evidence_refs = vec!["run:e1/check:9".into(), "run:e1".into()]
        }),
    ];
    for (why, change) in controls {
        let (_dir, store) = fixture();
        let mut candidate = reviewed(&store, lesson("e1", "worker-a", ZERO));
        change(&store, &mut candidate);
        let decision = store.curate_stage_retrospective(REPO, candidate).unwrap();
        assert_eq!(decision.outcome, StageRetroOutcome::Promoted, "{why}");
    }
}
