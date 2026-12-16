use super::*;
use crate::{
    classify::BranchCheck,
    mirror::{AttemptGit, MirrorManager},
};
use std::fs;

#[test]
fn scope_matches_whole_components_and_unicode_names() {
    for (rule, path, expected) in [
        ("**/guide.md", "guide.md", true),
        ("docs/**/guide.md", "docs/guide.md", true),
        ("docs/**/guide.md", "docs/a/b/guide.md", true),
        ("docs/**/guide.md", "docs/a/b/intro-guide.md", false),
        ("docs/**/guide.md", "docs-old/guide.md", false),
        ("docs/*/guide.md", "docs/a/b/guide.md", false),
        ("docs/**", "docs", false),
        ("docs", "docs", true),
        ("docs/", "docs", false),
        ("docs", "docs-old/page.md", false),
        ("docs/?.md", "docs/图.md", true),
        ("docs/[甲乙].md", "docs/甲.md", true),
        ("docs/[!甲乙].md", "docs/甲.md", false),
        ("docs/[a-z].md", "docs/b.md", true),
        ("docs/[[]1].md", "docs/[1].md", true),
        ("docs/[*][?].md", "docs/*?.md", true),
        (r"docs\**\guide.md", "docs/guide.md", true),
        ("docs/guide.md", r"docs\guide.md", false),
        ("docs/*", "docs/兄 弟\n[1].md", true),
    ] {
        assert_eq!(
            matches_touched_rule(path, rule),
            expected,
            "{path:?} vs {rule:?}"
        );
    }
}

#[test]
fn scope_needs_real_relative_path_evidence() {
    let all = ["**".to_owned()];
    assert!(!validate_touched_paths(&[], &all).allowed);
    assert!(!validate_touched_paths(&["docs/a.md".into()], &[]).allowed);
    for path in [
        "",
        ".",
        "docs/../a",
        "docs//a",
        "/docs/a",
        "docs/.",
        "./docs/a",
        "a\0b",
    ] {
        let result = validate_touched_paths(&[path.to_owned()], &all);
        assert!(!result.allowed, "{path:?}");
        assert_eq!(result.violations, [path]);
    }
}

#[test]
fn diff_evidence_requires_complete_nonempty_nul_records() {
    let parse = |stdout: &[u8]| {
        parse_touched_paths(Output {
            status: Default::default(),
            stdout: stdout.to_vec(),
            stderr: Vec::new(),
        })
    };
    assert_eq!(parse(b"a\nb\0c\0").unwrap(), ["a\nb", "c"]);
    for invalid in [b"a\0b".as_slice(), b"a\0\0", b"\xff\0"] {
        assert!(parse(invalid).is_err());
    }
}

#[test]
fn stage_and_mirror_agree_on_rename_endpoints_and_literal_names() {
    let dir = tempfile::tempdir().unwrap();
    let mirror = MirrorManager::new(dir.path()).unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir_all(repo.join("legacy")).unwrap();
    let git = |args: &[&str]| mirror.require(&repo, args, "fixture").unwrap();
    git(&["init", "-b", "main", "--template="]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    let old = "legacy/手册.md";
    let new = "docs/指南/新手册.md";
    let note = "docs/[1].md";
    fs::write(repo.join(old), "v1").unwrap();
    git(&["add", "."]);
    git(&["commit", "--no-gpg-sign", "-m", "base"]);
    let attempt = AttemptGit {
        run: mirror.admit(&repo, "r1234abcd", "main").unwrap(),
        number: 1,
    };
    let cwd = mirror.prepare_attempt(&attempt).unwrap().cwd;
    fs::create_dir_all(cwd.join("docs/指南")).unwrap();
    fs::rename(cwd.join(old), cwd.join(new)).unwrap();
    fs::write(cwd.join(note), "notes").unwrap();

    // The selector is literal; the Ticket uses patterns. No partial publish.
    let selected = [old.to_owned(), new.to_owned(), note.to_owned()];
    let stage = |rules: &[String]| {
        mirror.commit_and_stage(&attempt, None, "move docs", Some(&selected), rules, || true)
    };
    assert!(matches!(
        mirror.commit_and_stage(
            &attempt,
            None,
            "empty selection",
            Some(&[]),
            &["**".into()],
            || true
        ),
        Err(GitError::Invalid("Expected literal Attempt-relative paths"))
    ));
    let denied = [
        (vec!["docs/**".into()], old),
        (
            vec![old.into(), "docs/[[]1].md".into(), "docs/**/手册.md".into()],
            new,
        ),
    ];
    for (rules, _) in &denied {
        assert!(matches!(
            stage(rules),
            Err(GitError::Invalid(
                "Changes are outside the Ticket path scope"
            ))
        ));
        assert_eq!(mirror.reconcile(&attempt), BranchCheck::Absent);
        assert_eq!(fs::read_to_string(cwd.join(new)).unwrap(), "v1");
    }
    let allowed = [
        old.into(),
        "docs/[[]1].md".into(),
        format!("docs/{}新手册.md", "**/".repeat(256)),
    ];
    let tip = stage(&allowed).unwrap();
    assert_eq!(
        mirror.reconcile(&attempt),
        BranchCheck::Present {
            tip: tip.clone(),
            problem: None
        }
    );
    let run = &attempt.run;
    let review =
        |rules: &[String]| check_touched_paths(&run.mirror, &run.base, &tip, rules).unwrap();
    assert!(review(&allowed).allowed);
    assert!(
        !check_touched_paths(&run.mirror, &run.base, &run.base, &allowed)
            .unwrap()
            .allowed
    );
    for (rules, path) in denied {
        assert_eq!(
            review(&rules),
            ScopeCheckResult {
                allowed: false,
                violations: vec![path.to_owned()]
            }
        );
    }
}
