use polyclave_store::{
    suggest_project_checks, Error, ProjectCheckEntry, ProjectCheckExecutor, Store,
};
use rusqlite::Connection;
use std::path::Path;

struct Fixture {
    dir: tempfile::TempDir,
    store: Store,
    repo: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        Self {
            store: Store::open(dir.path().join("db.sqlite")).unwrap(),
            repo: repo.to_str().unwrap().to_owned(),
            dir,
        }
    }
}

fn check(id: &str) -> ProjectCheckEntry {
    ProjectCheckEntry {
        id: id.to_owned(),
        name: format!("Check {id}"),
        program: "cargo".to_owned(),
        args: vec!["test".to_owned(), "a b; $(c)".to_owned()],
        cwd: String::new(),
        is_test: true,
        required_platforms: Vec::new(),
        trigger_paths: Vec::new(),
        executor: ProjectCheckExecutor::Host,
        confirmed: true,
        updated_at: String::new(),
    }
}

fn ids(checks: &[ProjectCheckEntry]) -> Vec<&str> {
    checks.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn upgrades_an_existing_ledger_and_keeps_its_settings() {
    let Fixture { dir, store, repo } = Fixture::new();
    let path = dir.path().join("db.sqlite");
    store
        .set_job_branch_host_checks_enabled(&repo, true)
        .unwrap();
    drop(store);
    // The table as it was before check lists existed.
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "ALTER TABLE project_settings DROP COLUMN verification_checks_json;
         ALTER TABLE project_settings DROP COLUMN host_checks_unset;",
    )
    .unwrap();
    drop(db);

    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.get_project_checks(&repo).unwrap(), None);
        assert_eq!(
            store.job_branch_host_checks_setting(&repo).unwrap(),
            Some(true)
        );
    }
    let store = Store::open(&path).unwrap();
    store.set_project_checks(&repo, &[check("a")]).unwrap();
    assert_eq!(
        store.job_branch_host_checks_setting(&repo).unwrap(),
        Some(true)
    );
}

#[test]
fn unconfigured_and_explicitly_empty_are_different() {
    let f = Fixture::new();
    assert_eq!(f.store.get_project_checks(&f.repo).unwrap(), None);
    let saved = f.store.set_project_checks(&f.repo, &[]).unwrap();
    assert!(saved.checks.is_empty());
    assert!(!saved.updated_at.is_empty());
    assert_eq!(f.store.get_project_checks(&f.repo).unwrap(), Some(saved));
    let other = f.dir.path().join("other");
    assert_eq!(
        f.store.get_project_checks(other.to_str().unwrap()).unwrap(),
        None
    );
    assert!(f.store.get_project_checks("  ").is_err());
    assert!(f.store.set_project_checks("", &[]).is_err());
}

#[test]
fn host_and_ci_checks_survive_a_reopen_and_are_replaced_as_a_whole() {
    let Fixture { dir, store, repo } = Fixture::new();
    let mut host = check("host");
    host.cwd = "apps/ui".to_owned();
    host.trigger_paths = vec!["apps/ui/".to_owned(), "Cargo.toml".to_owned()];
    host.updated_at = "from the caller".to_owned();
    let mut ci = check("ci");
    ci.program = "./scripts/privacy-scan.sh".to_owned();
    ci.executor = ProjectCheckExecutor::Ci;
    ci.required_platforms = vec!["macos".into(), "windows".into(), "linux".into()];
    ci.is_test = false;
    ci.confirmed = false;

    let saved = store
        .set_project_checks(&repo, &[host.clone(), ci.clone()])
        .unwrap();
    for entry in [&mut host, &mut ci] {
        entry.updated_at.clone_from(&saved.updated_at);
    }
    assert_eq!(saved.checks, [host, ci]);

    drop(store);
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    assert_eq!(store.get_project_checks(&repo).unwrap(), Some(saved));

    store.set_project_checks(&repo, &[check("new")]).unwrap();
    let now = store.get_project_checks(&repo).unwrap().unwrap();
    assert_eq!(ids(&now.checks), ["new"]);
}

#[test]
fn executor_is_lowercase_and_unknown_fields_are_refused() {
    let mut value = serde_json::to_value(check("a")).unwrap();
    assert_eq!(value["executor"], "host");
    value["executor"] = "ci".into();
    let ci: ProjectCheckEntry = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(ci.executor, ProjectCheckExecutor::Ci);
    value["required_platform"] = "macos".into();
    assert!(serde_json::from_value::<ProjectCheckEntry>(value).is_err());
}

#[test]
fn every_spelling_of_the_path_is_the_same_project() {
    let f = Fixture::new();
    // Registered before the folder exists, so only the raw spelling is known.
    let late = f.dir.path().join("late");
    let dotted = f.dir.path().join("repo/../late");
    let dotted = dotted.to_str().unwrap();
    f.store.set_project_checks(dotted, &[check("old")]).unwrap();
    std::fs::create_dir(&late).unwrap();

    // The switch moves to the canonical path without losing the list.
    f.store
        .set_job_branch_host_checks_enabled(dotted, true)
        .unwrap();
    let kept = f.store.get_project_checks(dotted).unwrap().unwrap();
    assert_eq!(ids(&kept.checks), ["old"]);

    f.store.set_project_checks(dotted, &[check("new")]).unwrap();
    for spelling in [dotted, late.to_str().unwrap()] {
        let policy = f.store.get_project_checks(spelling).unwrap().unwrap();
        assert_eq!(ids(&policy.checks), ["new"]);
        assert_eq!(
            f.store.job_branch_host_checks_setting(spelling).unwrap(),
            Some(true)
        );
    }
}

#[test]
fn a_check_list_does_not_switch_host_checks_off() {
    let f = Fixture::new();
    f.store.set_project_checks(&f.repo, &[check("a")]).unwrap();
    assert_eq!(
        f.store.job_branch_host_checks_setting(&f.repo).unwrap(),
        None
    );
    for enabled in [false, true] {
        f.store
            .set_job_branch_host_checks_enabled(&f.repo, enabled)
            .unwrap();
        f.store.set_project_checks(&f.repo, &[check("b")]).unwrap();
        assert_eq!(
            f.store.job_branch_host_checks_setting(&f.repo).unwrap(),
            Some(enabled)
        );
    }
}

#[test]
fn deleting_the_project_deletes_its_check_list() {
    let f = Fixture::new();
    let saved = f.store.set_project_checks(&f.repo, &[check("a")]).unwrap();
    f.store.delete_project(&saved.repo_cwd).unwrap();
    assert_eq!(f.store.get_project_checks(&f.repo).unwrap(), None);
}

#[test]
fn a_damaged_list_is_an_error_and_not_unconfigured() {
    let f = Fixture::new();
    f.store.set_project_checks(&f.repo, &[check("a")]).unwrap();
    for damaged in [
        "{".to_owned(),
        serde_json::json!({"updated_at": "now", "checks": [{
            "id": "a", "name": "a", "program": "a", "cwd": "../escape",
            "is_test": true, "executor": "host"
        }]})
        .to_string(),
    ] {
        f.store
            .write(move |db| {
                db.execute(
                    "UPDATE project_settings SET verification_checks_json=?1",
                    [damaged],
                )?;
                Ok(())
            })
            .unwrap();
        assert!(f.store.get_project_checks(&f.repo).is_err());
    }
}

#[test]
fn invalid_entries_are_refused_and_change_nothing() {
    let f = Fixture::new();
    let before = f
        .store
        .set_project_checks(&f.repo, &[check("kept")])
        .unwrap();
    let refused = |what: &str, checks: &[ProjectCheckEntry]| {
        assert!(
            matches!(
                f.store.set_project_checks(&f.repo, checks),
                Err(Error::InvalidDetail(_))
            ),
            "accepted {what}"
        );
        assert_eq!(
            f.store.get_project_checks(&f.repo).unwrap().as_ref(),
            Some(&before)
        );
    };
    let with = |edit: &dyn Fn(&mut ProjectCheckEntry)| {
        let mut entry = check("bad");
        edit(&mut entry);
        [check("good"), entry]
    };

    for path in [
        "../escape",
        "/abs",
        "a/../../b",
        "a/..",
        "..",
        ".",
        "a//b",
        "/",
        "C:/x",
        "C:x",
        "a\\..\\b",
        "\\\\server\\share",
        "a\0b",
        " a",
    ] {
        refused(&format!("cwd {path:?}"), &with(&|c| c.cwd = path.into()));
        refused(
            &format!("trigger {path:?}"),
            &with(&|c| c.trigger_paths = vec![path.into()]),
        );
    }
    for path in ["", "src/**", "src/?.rs"] {
        refused(
            &format!("trigger {path:?}"),
            &with(&|c| c.trigger_paths = vec![path.into()]),
        );
    }
    for blank in ["", "  "] {
        refused("blank id", &with(&|c| c.id = blank.into()));
        refused("blank name", &with(&|c| c.name = blank.into()));
        refused("blank program", &with(&|c| c.program = blank.into()));
    }
    for program in [
        "cargo test",
        "a;b",
        "a|b",
        "$(a)",
        "`a`",
        "a&b",
        "a\nb",
        "a\0",
        "/bin/sh",
        "../tool",
        "./../tool",
        "./",
        "-c",
        "bin\\tool",
    ] {
        refused(program, &with(&|c| c.program = program.into()));
    }
    refused("NUL arg", &with(&|c| c.args = vec!["a\0".into()]));
    refused("duplicate id", &with(&|c| c.id = "good".into()));
    for platform in ["freebsd", "macOS", ""] {
        refused(
            "platform",
            &with(&|c| c.required_platforms = vec!["linux".into(), platform.into()]),
        );
    }
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    dir
}

fn command_lines(root: &Path) -> Vec<String> {
    let checks = suggest_project_checks(root);
    assert!(checks.iter().all(|c| !c.confirmed));
    // Every suggestion can be saved as it is.
    let f = Fixture::new();
    let saved = f.store.set_project_checks(&f.repo, &checks).unwrap();
    assert!(saved.checks.iter().all(|c| !c.confirmed));
    checks
        .iter()
        .map(|c| {
            let kind = if c.is_test { "test" } else { "check" };
            format!("{kind}: {} {}", c.program, c.args.join(" "))
        })
        .collect()
}

const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };
const PACKAGE: &str =
    r#"{"scripts":{"test":"vitest run","build":"vite build","deploy":"./deploy"}}"#;

#[test]
fn suggests_checks_for_each_kind_of_project() {
    let rust = project(&[("Cargo.toml", "[package]\n")]);
    let mut expected = vec![
        "check: cargo fmt --all -- --check",
        "check: cargo clippy --workspace --all-targets -- -D warnings",
        "test: cargo test --workspace",
    ];
    assert_eq!(command_lines(rust.path()), expected);
    std::fs::write(rust.path().join("Cargo.lock"), "").unwrap();
    expected[1] = "check: cargo clippy --locked --workspace --all-targets -- -D warnings";
    expected[2] = "test: cargo test --locked --workspace";
    assert_eq!(command_lines(rust.path()), expected);

    let node = project(&[("package.json", PACKAGE)]);
    assert_eq!(
        command_lines(node.path()),
        ["check: npm run build", "test: npm run test"]
    );
    std::fs::write(node.path().join("pnpm-lock.yaml"), "").unwrap();
    assert_eq!(
        command_lines(node.path()),
        ["check: pnpm run build", "test: pnpm run test"]
    );

    let python = project(&[("pyproject.toml", "[project]\n[tool.ruff]\n")]);
    assert_eq!(
        command_lines(python.path()),
        [
            format!("check: {PYTHON} -m ruff check ."),
            format!("test: {PYTHON} -m pytest")
        ]
    );
    std::fs::write(python.path().join("uv.lock"), "").unwrap();
    assert_eq!(
        command_lines(python.path()),
        ["check: uv run ruff check .", "test: uv run pytest"]
    );

    let go = project(&[("go.mod", "module x\n")]);
    assert_eq!(
        command_lines(go.path()),
        ["check: go vet ./...", "test: go test ./..."]
    );
}

#[test]
fn suggests_nothing_without_a_usable_manifest() {
    let none: [&str; 0] = [];
    for files in [
        &[][..],
        &[("package.json", "not json")],
        &[("package.json", "{}")],
        &[(
            "package.json",
            r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#,
        )],
    ] {
        assert_eq!(command_lines(project(files).path()), none);
    }
    let dir = project(&[]);
    std::fs::create_dir(dir.path().join("Cargo.toml")).unwrap();
    assert_eq!(command_lines(dir.path()), none);
    assert_eq!(command_lines(&dir.path().join("missing")), none);
}

/// Runs the helper in a child whose `PATH` holds only traps that leave a mark.
#[cfg(unix)]
#[test]
fn suggesting_starts_no_process_and_writes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    const ROOT: &str = "PROJECT_CHECKS_SUGGEST_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        assert_eq!(suggest_project_checks(Path::new(&root)).len(), 9);
        return;
    }
    let listing = |root: &Path| {
        let mut files: Vec<_> = std::fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .map(|path| (std::fs::read(&path).unwrap(), path))
            .collect();
        files.sort();
        files
    };

    let root = project(&[
        ("Cargo.toml", "[package]\n"),
        ("package.json", PACKAGE),
        ("pyproject.toml", "[tool.ruff]\n"),
        ("go.mod", "module x\n"),
    ]);
    let traps = tempfile::tempdir().unwrap();
    let mark = traps.path().join("mark");
    for name in [
        "cargo", "rustc", "npm", "node", "python3", "uv", "go", "git", "sh",
    ] {
        let trap = traps.path().join(name);
        std::fs::write(&trap, format!("#!/bin/sh\n: > '{}'\n", mark.display())).unwrap();
        std::fs::set_permissions(&trap, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // The trap works.
    assert!(Command::new(traps.path().join("cargo"))
        .status()
        .unwrap()
        .success());
    std::fs::remove_file(&mark).unwrap();

    let before = listing(root.path());
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "suggesting_starts_no_process_and_writes_nothing"])
        .env("PATH", traps.path())
        .env(ROOT, root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    assert!(!mark.exists(), "a process was started");
    assert_eq!(listing(root.path()), before);
}
