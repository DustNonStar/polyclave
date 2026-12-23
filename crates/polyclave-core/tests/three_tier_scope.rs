//! Three-tier file scope through the public API, and on a real bare mirror.
use polyclave_core::{
    mirror::MirrorManager,
    scope::{
        check_three_tier_paths, check_touched_paths, validate_touched_paths, ClassifiedPath,
        ScopePolicy, ScopeTier,
    },
};
use std::{fs, path::Path};

#[allow(dead_code)] // Only `git` is used here.
mod common;
use common::git;

fn rules(rules: &[&str]) -> Vec<String> {
    rules.iter().map(|rule| (*rule).to_owned()).collect()
}

fn policy(allowed: &[&str], expandable: &[&str]) -> ScopePolicy {
    ScopePolicy {
        allowed_paths: rules(allowed),
        expandable_paths: rules(expandable),
        ..Default::default()
    }
}

fn assert_refused(policy: &ScopePolicy, path: &str, tier: ScopeTier) {
    assert_eq!(policy.classify_path(path), tier, "{path:?}");
    let result = policy.evaluate_expansion(&rules(&[path]));
    assert!(result.approved.is_empty(), "{path:?}: {result:?}");
    assert!(result.already_allowed.is_empty(), "{path:?}: {result:?}");
    let path = path.to_owned();
    assert_eq!(result.refused, [ClassifiedPath { path, tier }]);
}

#[test]
fn every_path_has_one_of_four_tiers() {
    let policy = policy(&["crates/a/src/**"], &["crates/a/tests/**", "crates/b/**"]);
    for (path, tier) in [
        ("crates/a/src/lib.rs", ScopeTier::Allowed),
        ("crates/a/tests/new.rs", ScopeTier::Expandable),
        ("crates/b/src/lib.rs", ScopeTier::Expandable),
        ("crates/b/Cargo.toml", ScopeTier::Protected),
        // Protected with or without an expandable rule that covers it.
        ("Cargo.lock", ScopeTier::Protected),
        ("crates/c/src/lib.rs", ScopeTier::OutOfScope),
        ("README.md", ScopeTier::OutOfScope),
    ] {
        assert_eq!(policy.classify_path(path), tier, "{path}");
    }

    let requested = rules(&[
        "crates/a/src/lib.rs",
        "crates/b/src/lib.rs",
        "crates/b/Cargo.toml",
        "README.md",
    ]);
    let result = policy.evaluate_expansion(&requested);
    assert_eq!(result.already_allowed, requested[..1]);
    assert_eq!(result.approved.len(), 1);
    assert_eq!(result.approved[0].path, requested[1]);
    assert_eq!(
        result.refused,
        [
            ClassifiedPath {
                path: requested[2].clone(),
                tier: ScopeTier::Protected
            },
            ClassifiedPath {
                path: requested[3].clone(),
                tier: ScopeTier::OutOfScope
            },
        ]
    );
    // Only what is allowed now passes a check of changes.
    assert!(policy.validate_paths(&requested[..1]).allowed);
    assert!(!policy.validate_paths(&requested[..2]).allowed);
    assert!(!policy.validate_paths(&[]).allowed);
}

#[test]
fn built_in_protection_wins_over_every_expandable_rule() {
    for expandable in [
        &["*", "**"][..],
        &["crates/**", ".github/**", "db/**", "**/*"],
        // Even a rule that names the protected files themselves.
        &["crates/foo/Cargo.toml", ".github/workflows/ci.yml", "**"],
    ] {
        let policy = policy(&["src/**"], expandable);
        for path in [
            "crates/foo/Cargo.toml",
            "Cargo.toml",
            "Cargo.lock",
            "package.json",
            "web/package-lock.json",
            "pnpm-lock.yaml",
            "web/yarn.lock",
            ".github/workflows/ci.yml",
            ".github/workflows/nested/ci.yml",
            // A file or link in place of a protected directory.
            ".github/workflows",
            "db/migrations",
            "migrations/0001.sql",
            "db/migrations/2026/0001.sql",
            ".env",
            ".env.local",
            "crates/foo/.env.production",
            "tls/server.pem",
            "tls/server.key",
            "store.p12",
            "store.pfx",
            "aws-credentials.json",
            "credentials/prod.json",
            ".npmrc",
            ".pypirc",
            // Case aliases name the same file on macOS and Windows.
            "CARGO.TOML",
            "crates/foo/cargo.toml",
            ".ENV",
            ".Env.Local",
            ".GitHub/Workflows/ci.yml",
            "db/Migrations/0001.sql",
            "AWS-Credentials.json",
            "server.PEM",
            "package.j\u{17f}on",
        ] {
            assert_refused(&policy, path, ScopeTier::Protected);
        }
    }
    // Similar names are ordinary files.
    let policy = policy(&[], &["**"]);
    for path in [
        "Cargo.toml.md",
        "docs/environment.md",
        "src/env.rs",
        "src/migrations.rs",
        "src/keys.rs",
        ".github/workflows-notes.md",
        "docs/.github/workflows/ci.yml",
    ] {
        assert_eq!(policy.classify_path(path), ScopeTier::Expandable, "{path}");
    }
}

#[test]
fn explicit_allowed_paths_stay_allowed_as_before() {
    let mut policy = policy(&["Cargo.toml", "crates/a/**"], &["**"]);
    policy.protected_paths = rules(&["crates/a/src/**"]);
    policy.forbidden_paths = rules(&["crates/a/old/**"]);
    let paths = [
        "Cargo.toml",
        "crates/a/Cargo.toml",
        "crates/a/src/lib.rs",
        "crates/a/old/x.rs",
        "CARGO.TOML",
        "crates/ab/x.rs",
        "crates/a/../b",
    ];
    for path in paths {
        let before = validate_touched_paths(&rules(&[path]), &policy.allowed_paths);
        let now = policy.validate_paths(&rules(&[path]));
        assert_eq!(now.allowed, before.allowed, "{path}");
    }
    assert!(policy.validate_paths(&rules(&paths[..4])).allowed);
    // The alias of an allowed name is not allowed, and it stays protected.
    assert_refused(&policy, "CARGO.TOML", ScopeTier::Protected);
}

#[test]
fn custom_protected_and_forbidden_rules_win_over_expandable() {
    let policy = ScopePolicy {
        allowed_paths: rules(&["src/**"]),
        expandable_paths: rules(&["**", "infra/prod/main.tf"]),
        protected_paths: rules(&["infra/prod", "docs/Policy.md"]),
        forbidden_paths: rules(&["vendor/**", "infra/prod/secret.tf", "legacy/Cargo.toml"]),
    };
    for path in ["infra/prod/main.tf", "INFRA/Prod/main.tf", "docs/policy.md"] {
        assert_refused(&policy, path, ScopeTier::Protected);
    }
    // Forbidden is final, also for a file that is protected as well.
    for path in [
        "vendor/lib.c",
        "Vendor/LIB.c",
        "infra/prod/secret.tf",
        "legacy/Cargo.toml",
    ] {
        assert_refused(&policy, path, ScopeTier::OutOfScope);
    }
    // Custom rules add to the built-in ones and end at directory boundaries.
    assert_refused(&policy, "Cargo.toml", ScopeTier::Protected);
    for path in ["infra/production/main.tf", "vendored/lib.c"] {
        assert_eq!(policy.classify_path(path), ScopeTier::Expandable, "{path}");
    }
    // Folding a class must not switch a rule off.
    let mut classes = policy;
    classes.protected_paths = rules(&["conf/[!a-z]*.yml", "conf/[A-z]x.yml"]);
    for path in ["conf/Prod.yml", "conf/_x.yml"] {
        assert_refused(&classes, path, ScopeTier::Protected);
    }
}

#[test]
fn directory_boundaries_and_invalid_paths() {
    let policy = policy(&["src"], &["crates/foo", "docs/"]);
    for (path, tier) in [
        ("src", ScopeTier::Allowed),
        ("src/lib.rs", ScopeTier::Allowed),
        ("src-old/lib.rs", ScopeTier::OutOfScope),
        ("crates/foo/lib.rs", ScopeTier::Expandable),
        ("crates/foobar/lib.rs", ScopeTier::OutOfScope),
        ("docs/a.md", ScopeTier::Expandable),
        ("docs-old/a.md", ScopeTier::OutOfScope),
    ] {
        assert_eq!(policy.classify_path(path), tier, "{path}");
    }
    let open = ScopePolicy {
        allowed_paths: rules(&["**"]),
        expandable_paths: rules(&["**"]),
        ..Default::default()
    };
    for path in [
        "",
        ".",
        "..",
        "src/../Cargo.toml",
        "./src/lib.rs",
        "/src/lib.rs",
        "src//lib.rs",
        "src/",
        r"src\lib.rs",
        ".git/config",
        "sub/.GIT/config",
        "C:/src/lib.rs",
        "a\0b",
    ] {
        assert_refused(&open, path, ScopeTier::OutOfScope);
    }
}

#[test]
fn an_approved_rule_unlocks_one_file_and_nothing_below_or_beside_it() {
    let before = policy(&["src/**"], &["**"]);
    for (path, others) in [
        // Could be a directory: its protected children must stay locked.
        (
            "crates/foo",
            &["crates/foo/Cargo.toml", "crates/foo/lib.rs", "crates/fo"][..],
        ),
        (".github", &[".github/workflows/ci.yml"]),
        // Patterns are literal names here.
        ("crates/*", &["crates/foo", "crates/foo/Cargo.toml"]),
        ("**", &["Cargo.toml", "a"]),
        ("crates/foo/[C]argo.toml", &["crates/foo/Cargo.toml"]),
        ("docs/[1].md", &["docs/1.md"]),
        ("docs/a?.md", &["docs/ab.md"]),
        ("docs/\u{6307}\u{5357}", &["docs/\u{6307}\u{5357}/a.md"]),
        ("docs/!", &["docs/!/a.md"]),
        ("docs/a]", &["docs/a]/a.md"]),
        ("docs/a-", &["docs/a-/a.md"]),
    ] {
        let result = before.evaluate_expansion(&rules(&[path]));
        assert!(result.refused.is_empty(), "{path}: {result:?}");
        assert_eq!(result.approved.len(), 1, "{path}");
        assert_eq!(result.approved[0].path, path);
        let mut after = before.clone();
        after.allowed_paths.push(result.approved[0].rule.clone());
        let allowed = |path: &str| {
            let old = validate_touched_paths(&rules(&[path]), &after.allowed_paths).allowed;
            assert_eq!(old, after.classify_path(path) == ScopeTier::Allowed);
            old
        };
        assert!(allowed(path), "{path}");
        for other in others {
            assert!(!allowed(other), "{path} unlocked {other}");
        }
    }
    // No exact rule can express this name, so it is refused, not widened.
    let result = before.evaluate_expansion(&rules(&["!"]));
    assert!(result.approved.is_empty());
    assert_eq!(result.refused[0].tier, ScopeTier::OutOfScope);
}

#[test]
fn policy_json_defaults_missing_rules() {
    let policy: ScopePolicy =
        serde_json::from_str(r#"{"allowed_paths":["src/**"],"expandable_paths":["**"]}"#).unwrap();
    assert_eq!(policy, self::policy(&["src/**"], &["**"]));
    assert_eq!(policy.classify_path(".env"), ScopeTier::Protected);
    assert_eq!(
        serde_json::to_value(ScopeTier::OutOfScope).unwrap(),
        "out_of_scope"
    );
}

#[test]
fn a_mirror_diff_checks_both_ends_of_a_rename() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let write = |path: &str, text: &str| {
        let path = repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let commit = |message: &str| {
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "--no-gpg-sign", "-m", message]);
        git(&repo, &["rev-parse", "HEAD"])
    };
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main", "--template="]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    // Git itself would report the moves below as renames.
    git(&repo, &["config", "diff.renames", "true"]);
    let body = "pub fn moved() -> i32 { 1 }\n".repeat(20);
    write("crates/old/helper.rs", &body);
    write("crates/foo/Cargo.toml", &format!("# {body}"));
    let base = commit("base");

    git(&repo, &["mv", "crates/old/helper.rs", "crates/new.rs"]);
    let moved = commit("move a module");
    let summary = git(&repo, &["diff", "--name-status", &base, &moved]);
    assert!(summary.starts_with("R100"), "{summary}");
    git(&repo, &["mv", "crates/foo/Cargo.toml", "crates/foo.txt"]);
    let unprotected = commit("move a manifest away");

    let mirrors = MirrorManager::new(dir.path()).unwrap();
    let mirror = mirrors.admit(&repo, "r1234abcd", "main").unwrap().mirror;
    assert_eq!(git(&mirror, &["rev-parse", "--is-bare-repository"]), "true");
    let check = |from: &str, to: &str, policy: &ScopePolicy| {
        let result = check_three_tier_paths(Path::new(&mirror), from, to, policy).unwrap();
        // The two-tier check of the same rules agrees.
        let old = check_touched_paths(&mirror, from, to, &policy.allowed_paths).unwrap();
        assert_eq!(result.allowed, old.allowed);
        let tiers: Vec<_> = result.paths.into_iter().map(|p| (p.path, p.tier)).collect();
        (result.allowed, tiers)
    };
    let (old, new) = ("crates/old/helper.rs", "crates/new.rs");
    let mut scope = policy(&[new], &["crates/**"]);
    assert_eq!(
        check(&base, &moved, &scope),
        (
            false,
            vec![
                (new.to_owned(), ScopeTier::Allowed),
                (old.to_owned(), ScopeTier::Expandable),
            ]
        )
    );
    // Expansion of the other end, through the real approval, is enough.
    let grant = scope.evaluate_expansion(&rules(&[old]));
    scope.allowed_paths.push(grant.approved[0].rule.clone());
    assert!(check(&base, &moved, &scope).0);

    // Moving a protected file away is a change of the protected file.
    let scope = policy(&["crates/foo.txt"], &["crates/**"]);
    assert_eq!(
        check(&moved, &unprotected, &scope),
        (
            false,
            vec![
                ("crates/foo.txt".to_owned(), ScopeTier::Allowed),
                ("crates/foo/Cargo.toml".to_owned(), ScopeTier::Protected),
            ]
        )
    );
    // An empty range is no evidence.
    assert_eq!(check(&base, &base, &scope), (false, vec![]));
}
