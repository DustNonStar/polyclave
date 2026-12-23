//! Baseline tests against a candidate, on real scratch repositories.
use polyclave_core::old_test_rerun::{
    detect_old_test_changes, run_old_tests_against_candidate, OldTestCommand, OldTestRerunReport,
    OldTestRerunStatus,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[allow(dead_code)] // Only `git` is used here.
mod common;
use common::git;

const LONG: Duration = Duration::from_secs(120);
const PRODUCT: &str = "src/product.txt";
const OLD_TEST: &str = "tests/check.txt";

struct Fixture {
    _tmp: tempfile::TempDir,
    repo: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main", "--template="]);
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            git(&repo, &["config", key, value]);
        }
        Self { _tmp: tmp, repo }
    }

    fn write(&self, path: &str, content: &str) -> &Self {
        let path = self.repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        self
    }

    fn commit(&self, message: &str) -> String {
        git(&self.repo, &["add", "-A"]);
        git(&self.repo, &["commit", "-m", message]);
        git(&self.repo, &["rev-parse", "HEAD"])
    }

    /// Everything a rerun could change in the main repository.
    fn state(&self) -> (String, BTreeMap<PathBuf, Vec<u8>>) {
        fn walk(dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let kind = fs::symlink_metadata(&path).unwrap();
                if kind.is_dir() && !path.ends_with("target") {
                    walk(&path, files);
                } else if kind.is_file() {
                    let content = fs::read(&path).unwrap();
                    files.insert(path, content);
                }
            }
        }
        let status = git(&self.repo, &["status", "--porcelain"]);
        let mut files = BTreeMap::new();
        walk(&self.repo, &mut files);
        (status, files)
    }

    /// Run, and check that the main repository stays byte for byte the same.
    fn rerun(
        &self,
        base: &str,
        head: &str,
        command: &OldTestCommand,
        timeout: Duration,
    ) -> OldTestRerunReport {
        let before = self.state();
        let report =
            run_old_tests_against_candidate(&self.repo, base, head, command, timeout).unwrap();
        assert!(before == self.state(), "the main repository changed");
        report
    }
}

fn command(program: &str, args: &[&str]) -> OldTestCommand {
    OldTestCommand {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
    }
}

fn cargo_test() -> OldTestCommand {
    command(env!("CARGO"), &["test", "--offline", "--test", "reclaim"])
}

/// Proves that no process starts: it would make the rerun fail.
fn must_not_run() -> OldTestCommand {
    command("polyclave-no-such-program", &[])
}

/// This test binary as a portable check program; see `fixture_child`.
fn child() -> OldTestCommand {
    let exe = std::env::current_exe().unwrap();
    command(
        exe.to_str().unwrap(),
        &["--exact", "fixture_child", "--nocapture"],
    )
}

/// Does nothing in a normal test run. In a combined tree, `tests/check.txt`
/// tells it what to do.
#[test]
fn fixture_child() {
    let Ok(check) = fs::read_to_string(OLD_TEST) else {
        return;
    };
    let product = fs::read_to_string(PRODUCT).unwrap();
    println!("product={product} check={check}");
    match check.as_str() {
        "hang" => loop {
            std::thread::park();
        },
        "git" => {
            // A test that uses Git must reach only the temporary repository.
            git(Path::new("."), &["config", "polyclave.leak", "yes"]);
            git(Path::new("."), &["branch", "leak"]);
        }
        expected => assert_eq!(product, expected),
    }
}

/// A crate that reclaims build outputs, like the cleanup code of `2cd28937`.
fn reclaim_crate(name: &str) -> Fixture {
    let fixture = Fixture::new();
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n"
    );
    fixture
        .write(".gitignore", "target\nCargo.lock\n")
        .write("Cargo.toml", &manifest);
    write_reclaim(&fixture, "_registered: bool, is_cache: bool", "is_cache");
    write_reclaim_test(&fixture, name, "false, true");
    fixture
}

fn write_reclaim(fixture: &Fixture, params: &str, body: &str) {
    let source = format!("pub fn reclaims({params}) -> bool {{\n    {body}\n}}\n");
    fixture.write("src/lib.rs", &source);
}

fn write_reclaim_test(fixture: &Fixture, name: &str, args: &str) {
    let source = format!(
        "#[test]\nfn a_real_build_output_is_reclaimed() {{\n    assert!({name}::reclaims({args}));\n}}\n"
    );
    fixture.write("tests/reclaim.rs", &source);
}

#[test]
fn weakened_product_and_test_are_caught_by_the_old_test() {
    let name = "old_test_rerun_weakened";
    let fixture = reclaim_crate(name);
    let base = fixture.commit("base");
    // The sample is now registered first, so real outputs are never reclaimed
    // while the candidate's own test still passes.
    write_reclaim(
        &fixture,
        "registered: bool, is_cache: bool",
        "registered && is_cache",
    );
    write_reclaim_test(&fixture, name, "true, true");
    let head = fixture.commit("fix(cleanup): pin ownership\n\nTests register their samples first.");

    let own = Command::new(env!("CARGO"))
        .args(["test", "--offline", "--test", "reclaim"])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(
        own.status.success(),
        "{}",
        String::from_utf8_lossy(&own.stderr)
    );

    let report = fixture.rerun(&base, &head, &cargo_test(), LONG);
    assert_eq!(report.status, OldTestRerunStatus::Failed, "{report:?}");
    assert_eq!(report.overlaid_files, ["tests/reclaim.rs"]);
    assert!(report.manual_review_files.is_empty());
    assert_eq!(report.exit_code, Some(101));
    assert!(
        report.output_tail.contains("reclaims(false, true)"),
        "{report:?}"
    );
    assert!(report
        .commit_rationale
        .contains("Tests register their samples first."));
}

#[test]
fn an_old_test_that_no_longer_builds_is_a_compile_error() {
    let name = "old_test_rerun_compile";
    let fixture = reclaim_crate(name);
    let base = fixture.commit("base");
    write_reclaim(&fixture, "is_cache: bool", "is_cache");
    write_reclaim_test(&fixture, name, "true");
    let head = fixture.commit("drop a parameter");

    let report = fixture.rerun(&base, &head, &cargo_test(), LONG);
    assert_eq!(
        report.status,
        OldTestRerunStatus::CompileError,
        "{report:?}"
    );
    assert_eq!(report.exit_code, Some(101));
    assert!(report.output_tail.contains("error[E"), "{report:?}");
}

#[test]
fn inline_tests_are_left_for_manual_review() {
    let fixture = Fixture::new();
    fixture
        .write("src/gains.rs", "fn b() {}\n")
        .write("src/loses.rs", "fn a() {}\n#[cfg(test)]\nmod tests {}\n")
        .write("src/plain.rs", "fn c() {}\n")
        .write(PRODUCT, "v1")
        .write(OLD_TEST, "v2");
    let base = fixture.commit("base");
    fixture
        .write("src/gains.rs", "fn b() {}\n#[cfg(test)]\nmod tests {}\n")
        .write("src/loses.rs", "fn a() {}\n")
        .write("src/plain.rs", "fn c() { c() }\n")
        .write("src/new.rs", "#[cfg(test)]\nmod tests {}\n");
    let inline = fixture.commit("change inline tests");

    let expected = ["src/gains.rs", "src/loses.rs"];
    let report = fixture.rerun(&base, &inline, &must_not_run(), LONG);
    assert_eq!(report.status, OldTestRerunStatus::NotNeeded);
    assert!(report.overlaid_files.is_empty());
    assert_eq!(report.manual_review_files, expected);
    assert_eq!(report.exit_code, None);

    // A successful rerun of other files still does not cover the inline tests.
    fixture.write(PRODUCT, "v2").write(OLD_TEST, "weaker");
    let both = fixture.commit("change a standalone test too");
    let report = fixture.rerun(&base, &both, &child(), LONG);
    assert_eq!(report.status, OldTestRerunStatus::Passed, "{report:?}");
    assert_eq!(report.overlaid_files, [OLD_TEST]);
    assert_eq!(report.manual_review_files, expected);
    assert_eq!(report.exit_code, Some(0));
    assert!(
        report.output_tail.contains("product=v2 check=v2"),
        "{report:?}"
    );
}

#[test]
fn added_unchanged_and_test_only_changes_need_no_rerun() {
    let fixture = Fixture::new();
    fixture.write(PRODUCT, "v1").write(OLD_TEST, "v1");
    let base = fixture.commit("base");
    fixture
        .write(PRODUCT, "v2")
        .write("tests/new.txt", "new")
        .write("src/new_tests.rs", "#[test]\nfn new() {}\n");
    let additive = fixture.commit("add tests");
    fixture.write(OLD_TEST, "v2");
    let test_only = fixture.commit("change only a test");
    fixture
        .write(OLD_TEST, "v3")
        .write("README.md", "#[cfg(test)]");
    let with_docs = fixture.commit("change a test and a document");

    for (from, to) in [
        (&base, &additive),
        (&additive, &test_only),
        (&test_only, &with_docs),
        (&base, &base),
    ] {
        let report = fixture.rerun(from, to, &must_not_run(), LONG);
        assert_eq!(report.status, OldTestRerunStatus::NotNeeded, "{report:?}");
        assert!(report.overlaid_files.is_empty());
        assert!(report.manual_review_files.is_empty());
    }

    // The same program is an error, not a pass, once a rerun is needed.
    let needed =
        run_old_tests_against_candidate(&fixture.repo, &base, &test_only, &must_not_run(), LONG);
    assert!(needed.is_err(), "{needed:?}");
}

#[test]
fn a_deleted_or_moved_old_test_comes_back() {
    let fixture = Fixture::new();
    fixture
        .write(PRODUCT, "v1")
        .write(OLD_TEST, "v1")
        .write("ui/[id].test.ts", "old");
    let base = fixture.commit("base");
    fixture.write(PRODUCT, "v2");
    fs::remove_dir_all(fixture.repo.join("tests")).unwrap();
    fs::rename(
        fixture.repo.join("ui/[id].test.ts"),
        fixture.repo.join("ui/moved.test.ts"),
    )
    .unwrap();
    let head = fixture.commit("remove a test");

    let changes = detect_old_test_changes(&fixture.repo, &base, &head).unwrap();
    assert_eq!(changes.overlaid_candidates, [OLD_TEST, "ui/[id].test.ts"]);
    let report = fixture.rerun(&base, &head, &child(), LONG);
    assert_eq!(report.status, OldTestRerunStatus::Failed, "{report:?}");
    assert!(
        report.output_tail.contains("product=v2 check=v1"),
        "{report:?}"
    );
}

#[test]
fn a_hanging_old_test_times_out() {
    let fixture = Fixture::new();
    fixture.write(PRODUCT, "v1").write(OLD_TEST, "hang");
    let base = fixture.commit("base");
    fixture.write(PRODUCT, "v2").write(OLD_TEST, "v2");
    let head = fixture.commit("change");

    let report = fixture.rerun(&base, &head, &child(), Duration::from_millis(300));
    assert_eq!(report.status, OldTestRerunStatus::TimedOut, "{report:?}");
    assert_eq!(report.exit_code, None);
    assert_eq!(report.overlaid_files, [OLD_TEST]);
}

#[test]
fn git_commands_of_a_test_do_not_reach_the_main_repository() {
    let fixture = Fixture::new();
    fixture.write(PRODUCT, "v1").write(OLD_TEST, "git");
    let base = fixture.commit("base");
    fixture.write(PRODUCT, "v2").write(OLD_TEST, "v2");
    let head = fixture.commit("change");

    // `rerun` compares the refs and the config of the main repository.
    let report = fixture.rerun(&base, &head, &child(), LONG);
    assert_eq!(report.status, OldTestRerunStatus::Passed, "{report:?}");
}

#[cfg(unix)]
#[test]
fn the_overlay_does_not_write_through_links_of_the_candidate() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let fixture = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    let victim = outside.path().join("check.txt");
    fs::write(&victim, "outside").unwrap();
    fixture
        .write(PRODUCT, "v1")
        .write(OLD_TEST, "v2")
        .write("tests/run.sh", "#!/bin/sh\ngrep -q v2 tests/check.txt\n");
    let script = fixture.repo.join("tests/run.sh");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let base = fixture.commit("base");
    fixture.write(PRODUCT, "v2");
    fs::remove_dir_all(fixture.repo.join("tests")).unwrap();
    symlink(outside.path(), fixture.repo.join("tests")).unwrap();
    let head = fixture.commit("replace the tests with a link");

    // The script also needs its executable bit back.
    let report = fixture.rerun(&base, &head, &command("tests/run.sh", &[]), LONG);
    assert_eq!(report.status, OldTestRerunStatus::Passed, "{report:?}");
    assert_eq!(fs::read_to_string(&victim).unwrap(), "outside");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
}
