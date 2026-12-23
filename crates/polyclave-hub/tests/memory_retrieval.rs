//! D16 acceptance counterexamples for role-scoped memory briefs.
//!
//! The `ledger_` tests go through a real SQLite `Store` and its production
//! `find_memory` query; the others drive the pure builder.

use polyclave_hub::provider::memory_brief::*;
use polyclave_hub::Error;
use polyclave_proto::{MemoryItemDto, MemoryKind, MemoryScope, MemoryStatus};
use polyclave_store::Store;
use serde_json::{json, Value};

const REPO_A: &str = "/work/frontend";
const REPO_B: &str = "/work/backend";

fn item(id: &str, kind: MemoryKind, title: &str, content: &str) -> MemoryItemDto {
    MemoryItemDto {
        id: id.into(),
        scope: MemoryScope::Project,
        repo_cwd: Some(REPO_A.into()),
        kind,
        title: title.into(),
        content: content.into(),
        tags: vec![],
        evidence: None,
        status: MemoryStatus::Verified,
        supersedes_id: None,
        created_by: "user".into(),
        source_run_id: None,
        source_turn_id: None,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    }
}

fn receipt(n: usize, sha: &str) -> MemoryItemDto {
    MemoryItemDto {
        scope: MemoryScope::Run,
        created_by: "host".into(),
        evidence: Some(json!({"source": "host_fact", "sha": sha})),
        updated_at: format!("2026-12-01T00:00:00.{n:03}Z"),
        ..item(
            &format!("receipt-{n:03}"),
            MemoryKind::Receipt,
            "Host verified the settings result",
            "Host verified the settings result",
        )
    }
}

fn settings() -> TaskTargets {
    TaskTargets {
        modules: vec!["settings".into()],
        ..Default::default()
    }
}

fn request(role: BriefRole) -> BriefRequest {
    BriefRequest::new(role, REPO_A, "T101", settings())
}

fn build(request: &BriefRequest, items: Vec<MemoryItemDto>) -> AssembledMemoryBrief {
    let brief = build_role_memory_brief(request, &MemorySnapshot::available(items)).unwrap();
    assert!(brief.text.len() <= request.byte_budget);
    brief
}

fn statuses(brief: &AssembledMemoryBrief, id: &str) -> Vec<ExposureStatus> {
    brief
        .exposures
        .iter()
        .filter(|r| r.memory_id == id)
        .map(|r| r.status)
        .collect()
}

fn gap(brief: &AssembledMemoryBrief, kind: BriefGapKind) -> Option<&BriefGap> {
    brief.gaps.iter().find(|g| g.kind == kind)
}

fn open_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("polyclave.sqlite")).unwrap();
    (dir, store)
}

fn insert(store: &Store, items: Vec<MemoryItemDto>) {
    fn name(value: impl serde::Serialize) -> String {
        serde_json::to_value(value)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }
    store
        .write(move |db| {
            for i in items {
                db.execute(
                    "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,
                       evidence_json,status,supersedes_id,created_by,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                    [
                        Some(i.id),
                        Some(name(i.scope)),
                        i.repo_cwd,
                        Some(name(i.kind)),
                        Some(i.title),
                        Some(i.content),
                        Some(serde_json::to_string(&i.tags)?),
                        i.evidence.map(|e| e.to_string()),
                        Some(name(i.status)),
                        i.supersedes_id,
                        Some(i.created_by),
                        Some(i.created_at),
                        Some(i.updated_at),
                    ],
                )?;
            }
            Ok(())
        })
        .unwrap();
}

// 1. Newer receipts never crowd out an early constraint.

#[test]
fn ledger_early_constraint_survives_more_than_a_page_of_newer_receipts() {
    let (_dir, store) = open_store();
    let mut items = vec![item(
        "early",
        MemoryKind::Constraint,
        "Defer is not cancel",
        "Deferring must never cancel the task, except on project deletion.",
    )];
    items.extend((0..150).map(|n| receipt(n, "old")));
    insert(&store, items);

    for role in [
        BriefRole::Hub,
        BriefRole::Manager,
        BriefRole::Worker,
        BriefRole::Reviewer,
        BriefRole::Council,
    ] {
        let request = request(role);
        let brief = build_role_memory_brief_from_store(&store, &request).unwrap();
        assert_eq!(brief.entries[0].memory_id, "early", "{role:?}");
        assert_eq!(brief.entries[0].form, EntryForm::Full);
        assert!(brief
            .text
            .contains("must never cancel the task, except on project deletion."));
        assert_eq!(statuses(&brief, "early"), [ExposureStatus::Delivered]);
        assert!(brief.text.len() <= request.byte_budget);
        assert!(gap(&brief, BriefGapKind::RetrievalUnavailable).is_none());
    }
}

#[test]
fn supplements_are_relevant_only_capped_and_deduplicated() {
    let mut items: Vec<_> = (0..60).map(|n| receipt(n, "old")).collect();
    let lesson = item(
        "lesson",
        MemoryKind::Pitfall,
        "Reload",
        "The settings module drops unsaved edits.",
    );
    items.push(lesson.clone());
    items.push(lesson);
    items.push(item(
        "unrelated",
        MemoryKind::CodebaseFact,
        "Icons",
        "Icons live in presettings and assets.",
    ));
    let mut request = request(BriefRole::Worker);
    request.max_supplements = 3;
    let brief = build(&request, items);

    // The old lesson outranks equally relevant newer receipts for a Worker.
    assert_eq!(brief.entries[0].memory_id, "lesson");
    assert_eq!(statuses(&brief, "lesson"), [ExposureStatus::Delivered]);
    assert_eq!(brief.text.matches("unsaved edits").count(), 1);
    assert_eq!(brief.entries.len(), 3);
    assert!(statuses(&brief, "unrelated").is_empty());
    assert!(!brief.text.contains("Icons"));
    let hits = brief
        .exposures
        .iter()
        .filter(|r| r.status == ExposureStatus::RetrievedHit)
        .count();
    assert_eq!(hits, 58);
}

#[test]
fn paths_match_across_separators() {
    let mut request = request(BriefRole::Worker);
    request.targets = TaskTargets {
        paths: vec!["crates\\hub\\src\\lib.rs".into()],
        ..Default::default()
    };
    let hit = item(
        "hit",
        MemoryKind::CodebaseFact,
        "Entry",
        "See crates/hub/src/lib.rs.",
    );
    // A shared generic file name is not relevance.
    let miss = item(
        "miss",
        MemoryKind::CodebaseFact,
        "Other",
        "See crates/ui/lib.rs.",
    );
    let brief = build(&request, vec![hit, miss]);
    assert_eq!(statuses(&brief, "hit"), [ExposureStatus::Delivered]);
    assert!(statuses(&brief, "miss").is_empty());
}

// 2. Cross-repository isolation.

fn two_settings_repos() -> Vec<MemoryItemDto> {
    let in_b = |i: MemoryItemDto| MemoryItemDto {
        repo_cwd: Some(REPO_B.into()),
        ..i
    };
    vec![
        item(
            "a-fact",
            MemoryKind::CodebaseFact,
            "Settings page",
            "The settings page lives in ui.",
        ),
        in_b(item(
            "b-contract",
            MemoryKind::Decision,
            "Settings API",
            "PUT /settings needs an etag.",
        )),
        in_b(item(
            "b-secret",
            MemoryKind::Constraint,
            "Settings vault",
            "The settings vault rotates hourly.",
        )),
        in_b(item(
            "b-fact",
            MemoryKind::CodebaseFact,
            "Settings table",
            "The settings table is sharded.",
        )),
    ]
}

fn contract(version: Option<&str>) -> AuthorizedContract {
    AuthorizedContract {
        repo_cwd: REPO_B.into(),
        memory_id: "b-contract".into(),
        version: version.map(Into::into),
    }
}

#[test]
fn ledger_same_module_name_does_not_leak_across_repositories() {
    let (_dir, store) = open_store();
    insert(&store, two_settings_repos());

    let mut request = request(BriefRole::Worker);
    let closed = build_role_memory_brief_from_store(&store, &request).unwrap();
    assert_eq!(closed.exposures.len(), 1);
    let whole = serde_json::to_string(&closed).unwrap();
    for leak in ["b-", REPO_B, "etag", "vault", "sharded"] {
        assert!(!whole.contains(leak), "{leak}");
    }

    request.authorized_contracts = vec![contract(None)];
    let open = build_role_memory_brief_from_store(&store, &request).unwrap();
    let ids: Vec<_> = open
        .exposures
        .iter()
        .map(|r| r.memory_id.as_str())
        .collect();
    assert_eq!(ids, ["b-contract", "a-fact"]);
    assert!(open.text.contains("PUT /settings needs an etag."));
    let whole = serde_json::to_string(&open).unwrap();
    for leak in ["b-secret", "b-fact", "vault", "sharded"] {
        assert!(!whole.contains(leak), "{leak}");
    }
}

#[test]
fn the_builder_itself_enforces_scope_on_an_overbroad_snapshot() {
    let request = request(BriefRole::Worker);
    let own_only = build(&request, two_settings_repos()[..1].to_vec());
    // Same output with and without the other repository's rows: no count leaks.
    assert_eq!(build(&request, two_settings_repos()), own_only);

    let mut run_history = two_settings_repos();
    run_history[1].scope = MemoryScope::Run;
    let mut asks = request;
    asks.authorized_contracts = vec![contract(None)];
    let brief = build(&asks, run_history);
    assert!(!brief.text.contains("etag"));
    assert_eq!(
        gap(&brief, BriefGapKind::StaleSource).unwrap().memory_ids,
        ["b-contract"]
    );
}

#[test]
fn a_contract_at_another_version_is_a_mismatch_not_an_absence() {
    let mut items = two_settings_repos();
    items[1].evidence = Some(json!({"interface_version": "2.1"}));
    let mut request = request(BriefRole::Worker);
    request.authorized_contracts = vec![contract(Some("2.0"))];
    let brief = build(&request, items.clone());
    assert_eq!(
        gap(&brief, BriefGapKind::VersionMismatch)
            .unwrap()
            .memory_ids,
        ["b-contract"]
    );
    assert!(brief.text.contains("version_mismatch"));
    assert!(!brief.text.contains("etag"));

    request.authorized_contracts = vec![contract(Some("2.1"))];
    assert!(build(&request, items).text.contains("b-contract@2.1"));
}

// 3. Superseded decisions.

fn replaced_decision(old_status: MemoryStatus) -> Vec<MemoryItemDto> {
    let old = MemoryItemDto {
        status: old_status,
        ..item("v1", MemoryKind::Decision, "Merge policy", "Merge by hand.")
    };
    let new = MemoryItemDto {
        supersedes_id: Some("v1".into()),
        ..item(
            "v2",
            MemoryKind::Decision,
            "Merge policy",
            "Merge by the gate.",
        )
    };
    vec![old, new]
}

#[test]
fn ledger_serves_the_replacement_and_never_the_superseded_decision() {
    let (dir, store) = open_store();
    insert(&store, replaced_decision(MemoryStatus::Superseded));
    let request = request(BriefRole::Hub);
    let before = build_role_memory_brief_from_store(&store, &request).unwrap();
    assert!(before.text.contains("Merge by the gate."));
    assert!(!before.text.contains("Merge by hand."));
    assert!(before.gaps.is_empty());
    drop(store);
    let store = Store::open(dir.path().join("polyclave.sqlite")).unwrap();
    assert_eq!(
        build_role_memory_brief_from_store(&store, &request).unwrap(),
        before
    );
}

#[test]
fn a_stale_cached_status_cannot_bring_a_superseded_decision_back() {
    // The cache still says v1 is verified; the replacement link wins.
    let brief = build(
        &request(BriefRole::Worker),
        replaced_decision(MemoryStatus::Verified),
    );
    assert!(!brief.text.contains("Merge by hand."));
    assert_eq!(statuses(&brief, "v2"), [ExposureStatus::Delivered]);
    assert!(brief.gaps.is_empty());

    // Two snapshots of one row: the later, archived one wins, and says so.
    let fresh = item("x", MemoryKind::Constraint, "Rule", "Old rule text.");
    let archived = MemoryItemDto {
        status: MemoryStatus::Archived,
        updated_at: "2026-02-01T00:00:00.000Z".into(),
        ..fresh.clone()
    };
    let brief = build(&request(BriefRole::Worker), vec![archived, fresh]);
    assert!(!brief.text.contains("Old rule text."));
    assert_eq!(
        gap(&brief, BriefGapKind::StaleSource).unwrap().memory_ids,
        ["x"]
    );

    // A proposal is not a replacement until it is verified.
    let mut proposal = replaced_decision(MemoryStatus::Verified);
    proposal[1].status = MemoryStatus::Candidate;
    let brief = build(&request(BriefRole::Worker), proposal);
    assert!(brief.text.contains("Merge by hand."));
    assert!(!brief.text.contains("Merge by the gate."));
}

// 4. Blind review.

fn labelled(id: &str, tag: Option<&str>, evidence: Option<Value>, text: &str) -> MemoryItemDto {
    MemoryItemDto {
        tags: tag.into_iter().map(Into::into).collect(),
        evidence,
        ..item(id, MemoryKind::Constraint, id, text)
    }
}

#[test]
fn blind_reviewer_gets_requirements_and_host_evidence_only() {
    let from_run = |run: &str, i: MemoryItemDto| MemoryItemDto {
        created_by: "codex".into(),
        source_run_id: Some(run.into()),
        ..i
    };
    let mut fact = item(
        "fact",
        MemoryKind::CodebaseFact,
        "Settings store",
        "The settings store is a map.",
    );
    fact.evidence = Some(json!({"sha": "base"}));
    let mut later_fact = fact.clone();
    later_fact.id = "later-fact".into();
    later_fact.evidence = Some(json!({"sha": "later"}));

    let items = vec![
        item(
            "rule",
            MemoryKind::Constraint,
            "Settings",
            "Settings must keep an etag.",
        ),
        receipt(1, "cand"),
        receipt(2, "older"),
        fact,
        later_fact,
        from_run(
            "r1",
            item(
                "claim",
                MemoryKind::Decision,
                "Done",
                "ZZ all settings cases handled.",
            ),
        ),
        labelled("tagged-claim", Some("self-claim"), None, "ZZ solid work"),
        labelled(
            "verdict",
            None,
            Some(json!({"verdict": "APPROVE"})),
            "ZZ ok",
        ),
        labelled("score", Some("score"), None, "ZZ 9 of 10"),
        labelled("note", Some("private_note"), None, "ZZ musing"),
        labelled("fix", Some("subsequent fix"), None, "ZZ patched later"),
        labelled(
            "mixed",
            None,
            None,
            "ZZ Settings need an etag. The previous reviewer approved this.",
        ),
        item(
            "progress",
            MemoryKind::Progress,
            "Status",
            "ZZ settings nearly done",
        ),
        from_run(
            "r0",
            item(
                "other-run-rule",
                MemoryKind::Constraint,
                "Ids",
                "Ids are never reused.",
            ),
        ),
    ];
    let mut request = request(BriefRole::Reviewer);
    request.subject_run_ids = vec!["r1".into()];
    request.candidate_sha = Some("cand".into());
    request.baseline_sha = Some("base".into());
    let brief = build(&request, items.clone());

    let shown: Vec<_> = brief.entries.iter().map(|e| e.memory_id.as_str()).collect();
    assert_eq!(shown, ["rule", "other-run-rule", "receipt-001", "fact"]);
    assert!(!brief.text.contains("ZZ"));

    use BlindExclusionReason as R;
    for (id, reason) in [
        ("claim", R::WorkerSelfClaim),
        ("tagged-claim", R::WorkerSelfClaim),
        ("verdict", R::PriorReviewOutcome),
        ("score", R::PriorReviewOutcome),
        ("note", R::PrivateNote),
        ("fix", R::SubsequentFix),
        ("mixed", R::MixedMaterial),
        ("progress", R::NotAllowlisted),
        ("receipt-002", R::NotBoundToCandidate),
        ("later-fact", R::NotBoundToCandidate),
    ] {
        let found = brief.exclusions.iter().find(|e| e.memory_id == id);
        assert_eq!(found.map(|e| e.reason), Some(reason), "{id}");
        assert_eq!(
            statuses(&brief, id),
            [ExposureStatus::ExcludedByBlindPolicy],
            "{id}"
        );
        // The reviewer is not told what kind of answer exists.
        assert!(!brief.text.contains(&format!("[{id}@")), "{id}");
    }
    assert_eq!(brief.exclusions.len(), 10);
    assert!(brief.text.contains("- withheld:"));

    // With the Runs under review unknown, no Run-authored text is trusted.
    request.subject_run_ids.clear();
    let brief = build(&request, items);
    assert_eq!(
        statuses(&brief, "other-run-rule"),
        [ExposureStatus::ExcludedByBlindPolicy]
    );
}

#[test]
fn private_notes_reach_only_the_manager_who_owns_them() {
    let note = labelled(
        "note",
        Some("private_note"),
        Some(json!({"owner_id": "m1"})),
        "ZZ settings musing",
    );
    for (role, requester, visible) in [
        (BriefRole::Manager, Some("m1"), true),
        (BriefRole::Manager, Some("m2"), false),
        (BriefRole::Manager, None, false),
        (BriefRole::Hub, Some("m1"), false),
        (BriefRole::Worker, None, false),
        (BriefRole::Council, None, false),
    ] {
        let mut request = request(role);
        request.requester_id = requester.map(Into::into);
        let brief = build(&request, vec![note.clone()]);
        assert_eq!(brief.text.contains("ZZ"), visible, "{role:?} {requester:?}");
        assert_eq!(!brief.exposures.is_empty(), visible);
    }
}

#[test]
fn council_is_not_given_run_history() {
    let brief = build(&request(BriefRole::Council), vec![receipt(1, "x")]);
    assert!(brief.entries.is_empty());
    assert_eq!(
        statuses(&brief, "receipt-001"),
        [ExposureStatus::RetrievedHit]
    );
}

// 5. Tight budgets.

#[test]
fn tight_budget_keeps_constraints_and_lists_what_to_expand() {
    let filler = "Background prose about settings history.\n".repeat(20);
    let mut items: Vec<_> = (0..4)
        .map(|n| {
            item(
                &format!("c{n}"),
                MemoryKind::Constraint,
                &format!("Rule {n}"),
                &format!("{filler}Never skip step {n} unless the API is older than v2.{n}."),
            )
        })
        .collect();
    items.push(item("extra", MemoryKind::CodebaseFact, "Settings", &filler));
    let mut request = request(BriefRole::Worker);
    request.byte_budget = 1300;
    let brief = build(&request, items.clone());

    for n in 0..4 {
        let id = format!("c{n}");
        let entry = brief.entries.iter().find(|e| e.memory_id == id).unwrap();
        assert_ne!(entry.form, EntryForm::Full);
        if entry.form == EntryForm::ConstraintSummary {
            assert!(brief.text.contains(&format!(
                "Never skip step {n} unless the API is older than v2.{n}."
            )));
        }
        assert_eq!(statuses(&brief, &id), [ExposureStatus::OmittedForBudget]);
    }
    assert!(brief
        .entries
        .iter()
        .any(|e| e.form == EntryForm::ConstraintSummary));
    assert_eq!(
        statuses(&brief, "extra"),
        [ExposureStatus::OmittedForBudget]
    );
    assert_eq!(brief.expand_required, ["c0", "c1", "c2", "c3", "extra"]);
    assert!(brief
        .text
        .contains("expand_required (5 items): c0 c1 c2 c3 extra\n"));

    request.byte_budget = 20_000;
    let brief = build(&request, items);
    assert!(brief.expand_required.is_empty());
    assert!(brief
        .exposures
        .iter()
        .all(|r| r.status == ExposureStatus::Delivered));
}

#[test]
fn more_constraints_than_fit_are_all_accounted_for() {
    let items: Vec<_> = (0..90)
        .map(|n| {
            item(
                &format!("constraint-{n:03}"),
                MemoryKind::Constraint,
                &"Long <title> & more ".repeat(5),
                "Do not.",
            )
        })
        .collect();
    for budget in [MIN_BRIEF_BYTES, 1500, 4000] {
        let mut request = request(BriefRole::Worker);
        request.byte_budget = budget;
        let brief = build(&request, items.clone());
        assert_eq!(brief.exposures.len(), 90);
        let full = brief
            .entries
            .iter()
            .filter(|e| e.form == EntryForm::Full)
            .count();
        assert_eq!(brief.expand_required.len(), 90 - full);
        assert!(brief.text.contains(" more\n"));
        assert!(!brief.text.contains("<title>"));
    }
    let mut request = request(BriefRole::Worker);
    request.byte_budget = MIN_BRIEF_BYTES - 1;
    assert!(matches!(
        build_role_memory_brief(&request, &MemorySnapshot::available(items)),
        Err(Error::Limit)
    ));
}

// 6. Errors are not absences.

#[test]
fn ledger_read_failure_is_not_reported_as_no_conventions() {
    let (_dir, store) = open_store();
    let request = request(BriefRole::Worker);
    let empty = build_role_memory_brief_from_store(&store, &request).unwrap();
    assert_eq!(empty.gaps.len(), 1);
    assert_eq!(empty.gaps[0].kind, BriefGapKind::NoMatches);

    store
        .write(|db| {
            db.execute("ALTER TABLE memory_items RENAME TO memory_items_gone", [])?;
            Ok(())
        })
        .unwrap();
    let broken = build_role_memory_brief_from_store(&store, &request).unwrap();
    assert_eq!(broken.gaps.len(), 1);
    assert_eq!(broken.gaps[0].kind, BriefGapKind::RetrievalUnavailable);
    assert!(broken.text.contains("do not assume there are none"));
    assert!(!broken.text.contains("no_matches"));
    // The raw storage error stays with the host.
    assert!(!broken.text.contains("no such table"));
}

#[test]
fn ledger_more_mandatory_rows_than_a_page_is_reported() {
    let (_dir, store) = open_store();
    insert(
        &store,
        (0..101)
            .map(|n| item(&format!("c{n:03}"), MemoryKind::Constraint, "Rule", "Must."))
            .collect(),
    );
    let brief = build_role_memory_brief_from_store(&store, &request(BriefRole::Worker)).unwrap();
    assert!(gap(&brief, BriefGapKind::RetrievalUnavailable).is_some());
}

#[test]
fn a_partial_failure_keeps_what_was_read_and_still_warns() {
    let mut snapshot = MemorySnapshot::unavailable("search index offline");
    snapshot
        .items
        .push(item("rule", MemoryKind::Constraint, "Rule", "Must hold."));
    let mut request = request(BriefRole::Worker);
    request.authorized_contracts = vec![contract(None)];
    let brief = build_role_memory_brief(&request, &snapshot).unwrap();
    assert!(brief.text.contains("Must hold."));
    assert!(brief.text.contains("retrieval_unavailable"));
    // Unknown is not "retired".
    assert!(gap(&brief, BriefGapKind::StaleSource).is_none());
}

#[test]
fn an_unauthenticated_scope_is_refused() {
    for (repo, task) in [("", "T1"), (REPO_A, " ")] {
        let request = BriefRequest::new(BriefRole::Hub, repo, task, settings());
        assert!(matches!(
            build_role_memory_brief(&request, &MemorySnapshot::default()),
            Err(Error::Policy)
        ));
    }
}

// Adoption accounting.

#[test]
fn adoption_needs_evidence_and_silence_stays_unknown() {
    let brief = build(
        &request(BriefRole::Worker),
        vec![
            item("used", MemoryKind::Constraint, "A", "Must a."),
            item("silent", MemoryKind::Constraint, "B", "Must b."),
        ],
    );
    let mut records = brief.exposures;
    assert!(records
        .iter()
        .all(|r| r.role == BriefRole::Worker && r.task_id == "T101"));
    let proof = |id: &str, evidence_ref: &str| AdoptionEvidence {
        memory_id: id.into(),
        version: "2026-01-01T00:00:00.000Z".into(),
        task_id: "T101".into(),
        evidence_ref: evidence_ref.into(),
    };
    let of = |records: &[MemoryExposureRecord], id: &str| -> Vec<ExposureStatus> {
        records
            .iter()
            .filter(|r| r.memory_id == id)
            .map(|r| r.status)
            .collect()
    };

    let before = records.clone();
    for bad in [proof("used", " "), proof("never-sent", "run:r1")] {
        assert!(settle_adoption(&mut records, &[bad]).is_err());
        assert_eq!(records, before);
    }

    use ExposureStatus::{Delivered, Unknown, VerifiedAdopted};
    for _ in 0..2 {
        settle_adoption(&mut records, &[proof("used", "run:r1/check:2")]).unwrap();
        assert_eq!(of(&records, "used"), [Delivered, VerifiedAdopted]);
        assert_eq!(of(&records, "silent"), [Delivered, Unknown]);
    }
    settle_adoption(&mut records, &[proof("silent", "run:r2/check:1")]).unwrap();
    assert_eq!(
        of(&records, "silent"),
        [Delivered, Unknown, VerifiedAdopted]
    );
}

// The live prompt path.

#[test]
fn session_prompt_marks_what_the_budget_left_out() {
    use polyclave_hub::provider::{assemble, session_memory, ChatMessage, Role};
    let (_dir, store) = open_store();
    let filler = "Background detail about the queue and its history\n".repeat(80);
    let mut items = vec![item(
        "early",
        MemoryKind::Constraint,
        "Defer is not cancel",
        &format!("{filler}Never cancel, except on project deletion.\n{filler}"),
    )];
    items.extend((0..55).map(|n| receipt(n, "old")));
    insert(&store, items.clone());
    let input = || ChatMessage::text(Role::User, "go");
    let prompt = |memory: &[MemoryItemDto]| {
        assemble("system", memory, "", &[], &Value::Null, input()).unwrap()[0]
            .content
            .clone()
    };
    let live = session_memory(&store, &request(BriefRole::Hub)).unwrap();
    // Rows handed over directly follow the same rules as the ledger path.
    for text in [prompt(&live), prompt(&items)] {
        assert!(
            text.contains("Never cancel, except on project deletion."),
            "{text}"
        );
        assert!(text.contains("[summary; expand before acting]"), "{text}");
        assert!(text.contains(" items): early"), "{text}");
    }
}

#[test]
fn task_targets_come_from_the_words_of_a_request() {
    let targets = TaskTargets::from_text(
        "Please fix src/db.rs, crates\\hub\\api.rs and presettings (see https://example.invalid/x). 修复设置 E0499",
    );
    assert_eq!(targets.paths, ["src/db.rs", "crates\\hub\\api.rs"]);
    assert_eq!(
        targets.keywords,
        ["presettings", "修复", "复设", "设置", "e0499"]
    );
    let long = (0..500)
        .map(|n| format!("word{n} dir/file{n} "))
        .collect::<String>();
    let bounded = TaskTargets::from_text(&long);
    assert!(bounded.paths.len() + bounded.keywords.len() <= 24);
    assert_eq!(TaskTargets::from_text(" \n/ :: "), TaskTargets::default());
}
