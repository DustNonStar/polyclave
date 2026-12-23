//! Real-path tests for D08 combination verification with local scratch repos.

use polyclave_hub::stage_delivery::{
    verify_stage_combination, DeliveryTarget, StageTicketCandidate,
};
use polyclave_proto::delivery_receipt::{
    FailureCategory, ProtectedActionTier, StructuredFailureReceipt,
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Repo {
    dir: tempfile::TempDir,
}

impl Repo {
    /// `main` and `lead/stage-1` both start at one commit with `shared.txt`.
    fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        repo.git(&["init", "-q", "-b", "main", "--template="]);
        repo.commit("shared.txt", "base\n");
        repo.git(&["branch", "lead/stage-1"]);
        repo
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .current_dir(self.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn commit(&self, file: &str, content: &str) -> String {
        fs::write(self.path().join(file), content).unwrap();
        self.git(&["add", "--", file]);
        self.git(&["commit", "-q", "-m", &format!("write {file}")]);
        self.sha("HEAD")
    }

    fn sha(&self, revision: &str) -> String {
        self.git(&["rev-parse", revision])
    }

    /// One commit on a new branch from `main`; leaves `main` checked out.
    fn ticket(&self, id: &str, file: &str, content: &str) -> StageTicketCandidate {
        let base_sha = self.sha("main");
        self.git(&["checkout", "-q", "-b", &format!("agent/{id}"), "main"]);
        let head_sha = self.commit(file, content);
        self.git(&["checkout", "-q", "main"]);
        StageTicketCandidate {
            ticket_id: id.into(),
            base_sha,
            head_sha,
        }
    }

    fn stage_target(&self) -> DeliveryTarget {
        DeliveryTarget::StageBranch {
            stage_branch: "lead/stage-1".into(),
            expected_stage_sha: self.sha("lead/stage-1"),
            base_main: "main".into(),
            expected_main_sha: self.sha("main"),
        }
    }

    fn main_target(&self) -> DeliveryTarget {
        DeliveryTarget::PerTicketMain {
            main_branch: "main".into(),
            expected_main_sha: self.sha("main"),
        }
    }

    /// Every file in the repository, including all of `.git`, with its content.
    fn snapshot(&self) -> BTreeSet<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut BTreeSet<(PathBuf, Vec<u8>)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    let content = fs::read(&path).unwrap();
                    out.insert((path, content));
                }
            }
        }
        let mut files = BTreeSet::new();
        walk(self.path(), &mut files);
        files
    }
}

/// Expects a refusal that leaves the real repository byte-identical.
fn refuse(
    repo: &Repo,
    target: &DeliveryTarget,
    candidates: &[StageTicketCandidate],
) -> StructuredFailureReceipt {
    let before = repo.snapshot();
    let receipt = verify_stage_combination(repo.path(), target, candidates).unwrap_err();
    assert!(repo.snapshot() == before, "the real repository changed");
    receipt
}

#[test]
fn two_independent_tickets_combine_reproducibly_without_touching_the_repo() {
    let repo = Repo::new();
    let one = repo.ticket("T1", "one.txt", "one\n");
    let two = repo.ticket("T2", "two.txt", "two\n");
    let target = repo.stage_target();
    let tickets = [one.clone(), two];
    let before = repo.snapshot();

    let first = verify_stage_combination(repo.path(), &target, &tickets).unwrap();
    let second = verify_stage_combination(repo.path(), &target, &tickets).unwrap();

    assert!(repo.snapshot() == before, "the real repository changed");
    assert_eq!(first, second);
    assert_eq!(first.target, target);
    assert_eq!(first.integrated_tickets, ["T1", "T2"]);
    assert!(first.requires_full_gate_on_combined_sha);
    assert_ne!(first.combined_head_sha, one.head_sha);

    // Integrate by hand and compare with an independently built tree.
    repo.git(&["checkout", "-q", "-b", "expected", &one.head_sha]);
    repo.commit("two.txt", "two\n");
    assert_eq!(first.combined_tree_sha, repo.sha("HEAD^{tree}"));
}

#[test]
fn single_fast_forward_ticket_on_stage_still_requires_the_full_gate() {
    let repo = Repo::new();
    let one = repo.ticket("T1", "one.txt", "one\n");
    let target = repo.stage_target();
    let result =
        verify_stage_combination(repo.path(), &target, std::slice::from_ref(&one)).unwrap();
    assert_eq!(result.combined_head_sha, one.head_sha);
    assert!(result.requires_full_gate_on_combined_sha);
}

#[test]
fn conflicting_second_ticket_reports_the_files_and_changes_nothing() {
    let repo = Repo::new();
    let one = repo.ticket("T1", "shared.txt", "one\n");
    let two = repo.ticket("T2", "shared.txt", "two\n");
    let stage = repo.sha("lead/stage-1");

    let receipt = refuse(&repo, &repo.stage_target(), &[one, two.clone()]);

    assert_eq!(receipt.category, FailureCategory::MergeConflict);
    assert_eq!(receipt.affected_paths, ["shared.txt"]);
    assert!(receipt.recoverable);
    assert_eq!(
        receipt.evidence_refs,
        ["ticket:T2".to_owned(), format!("commit:{}", two.head_sha)]
    );
    assert_eq!(repo.sha("lead/stage-1"), stage);
}

#[test]
fn moved_stage_or_main_is_refused_with_both_shas() {
    for moved in ["lead/stage-1", "main"] {
        let repo = Repo::new();
        let one = repo.ticket("T1", "one.txt", "one\n");
        let target = repo.stage_target();
        let expected = repo.sha(moved);
        repo.git(&["checkout", "-q", moved]);
        let observed = repo.commit("later.txt", "later\n");

        let receipt = refuse(&repo, &target, &[one]);

        assert_eq!(receipt.category, FailureCategory::TargetMoved, "{moved}");
        assert_eq!(receipt.expected_sha, Some(expected), "{moved}");
        assert_eq!(receipt.observed_sha, Some(observed), "{moved}");
    }
}

#[test]
fn missing_stage_branch_is_target_moved_without_an_observed_sha() {
    let repo = Repo::new();
    let one = repo.ticket("T1", "one.txt", "one\n");
    let target = repo.stage_target();
    repo.git(&["branch", "-D", "lead/stage-1"]);
    let receipt = refuse(&repo, &target, &[one]);
    assert_eq!(receipt.category, FailureCategory::TargetMoved);
    assert!(receipt.expected_sha.is_some());
    assert_eq!(receipt.observed_sha, None);
}

#[test]
fn nested_branch_cannot_supply_a_missing_stage_tip() {
    let repo = Repo::new();
    let one = repo.ticket("T1", "one.txt", "one\n");
    repo.git(&["branch", "lead/stage/sub", "main"]);
    let target = DeliveryTarget::StageBranch {
        stage_branch: "lead/stage".into(),
        expected_stage_sha: repo.sha("lead/stage/sub"),
        base_main: "main".into(),
        expected_main_sha: repo.sha("main"),
    };
    let receipt = refuse(&repo, &target, &[one]);
    assert_eq!(receipt.category, FailureCategory::TargetMoved);
    assert_eq!(receipt.observed_sha, None);
}

#[test]
fn per_ticket_main_accepts_one_fast_forward_and_refuses_moved_main() {
    let repo = Repo::new();
    let one = repo.ticket("T1", "one.txt", "one\n");
    let target = repo.main_target();

    let result =
        verify_stage_combination(repo.path(), &target, std::slice::from_ref(&one)).unwrap();
    assert_eq!(result.combined_head_sha, one.head_sha);
    assert_eq!(
        result.combined_tree_sha,
        repo.sha(&format!("{}^{{tree}}", one.head_sha))
    );
    assert!(!result.requires_full_gate_on_combined_sha);

    let expected = repo.sha("main");
    let observed = repo.commit("later.txt", "later\n");
    let receipt = refuse(&repo, &target, std::slice::from_ref(&one));
    assert_eq!(receipt.category, FailureCategory::TargetMoved);
    assert_eq!(receipt.expected_sha, Some(expected));
    assert_eq!(receipt.observed_sha, Some(observed));

    // Against the new tip the ticket is no longer a fast-forward.
    let result = verify_stage_combination(repo.path(), &repo.main_target(), &[one]).unwrap();
    assert!(result.requires_full_gate_on_combined_sha);
}

#[test]
fn a_ticket_never_brings_in_commits_below_its_declared_base() {
    let repo = Repo::new();
    repo.git(&["checkout", "-q", "-b", "agent/T1", "main"]);
    let base_sha = repo.commit("undeclared.txt", "undeclared\n");
    let head_sha = repo.commit("one.txt", "one\n");
    repo.git(&["checkout", "-q", "-b", "expected", "main"]);
    repo.commit("one.txt", "one\n");
    let one = StageTicketCandidate {
        ticket_id: "T1".into(),
        base_sha,
        head_sha: head_sha.clone(),
    };

    let result = verify_stage_combination(repo.path(), &repo.stage_target(), &[one]).unwrap();

    assert_ne!(result.combined_head_sha, head_sha);
    assert_eq!(result.combined_tree_sha, repo.sha("expected^{tree}"));
}

#[test]
fn committed_line_ending_attributes_do_not_make_the_combination_dirty() {
    let repo = Repo::new();
    // CRLF content committed before the attribute that would normalize it.
    repo.commit("dos.txt", "a\r\nb\r\n");
    repo.commit(".gitattributes", "* text eol=lf\n");
    repo.git(&["branch", "-f", "lead/stage-1", "main"]);
    let one = repo.ticket("T1", "one.txt", "one\n");
    let two = repo.ticket("T2", "two.txt", "two\n");
    verify_stage_combination(repo.path(), &repo.stage_target(), &[one, two]).unwrap();
}

#[test]
fn malformed_requests_are_refused_by_policy() {
    let repo = Repo::new();
    let one = repo.ticket("T1", "one.txt", "one\n");
    let target = repo.stage_target();
    let with = |base: &str, head: &str| StageTicketCandidate {
        ticket_id: "T9".into(),
        base_sha: base.into(),
        head_sha: head.into(),
    };
    for candidates in [
        vec![],
        vec![one.clone(), one.clone()],
        vec![with(&one.base_sha, "HEAD")],
        vec![with(&one.base_sha, &"0".repeat(40))],
        vec![with(&one.head_sha, &one.base_sha)],
        vec![with(&one.head_sha, &one.head_sha)],
        // Already part of the combination after T1.
        vec![one.clone(), with(&one.base_sha, &one.head_sha)],
    ] {
        let receipt = refuse(&repo, &target, &candidates);
        assert_eq!(
            receipt.category,
            FailureCategory::PolicyRefused,
            "{candidates:?}"
        );
    }
}

#[test]
fn failure_receipt_round_trips_through_json() {
    let receipt = StructuredFailureReceipt {
        category: FailureCategory::TargetMoved,
        tier: ProtectedActionTier::Protected,
        summary: "main moved".into(),
        affected_paths: vec!["src/lib.rs".into()],
        expected_sha: Some("a".repeat(40)),
        observed_sha: None,
        recoverable: true,
        next_action: "Verify again".into(),
        evidence_refs: vec!["refs/heads/main".into()],
        recorded_at: "2026-12-23T00:00:00.000Z".into(),
    };
    let json = serde_json::to_value(&receipt).unwrap();
    assert_eq!(json["category"], "target_moved");
    assert_eq!(json["tier"], "protected");
    assert_eq!(json["observed_sha"], serde_json::Value::Null);
    assert_eq!(
        serde_json::from_value::<StructuredFailureReceipt>(json).unwrap(),
        receipt
    );
}
