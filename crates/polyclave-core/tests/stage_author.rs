mod common;
use common::{git, repository};
use polyclave_adapters::mcp::{AttemptScope, HostTools};
use polyclave_proto::TurnMode;
use polyclave_store::Error;
use serde_json::json;
use std::path::{Path, PathBuf};

fn setup() -> (
    tempfile::TempDir,
    polyclave_core::runs::RunManager,
    AttemptScope,
    PathBuf,
    PathBuf,
    String,
) {
    let (tmp, manager, mut request) = repository();
    let source = manager
        .store
        .hub_enqueue("hub", "author-test", "Change file")
        .unwrap();
    let ticket = manager.store.hub_ticket("hub", source.id, "Author test", json!({"goal":"Change file", "allowed_paths":["allowed.txt"], "forbidden_actions":[], "acceptance_criteria":[]}), 2).unwrap();
    request.ticket_id = Some(ticket.id);
    let (run, _) = manager.accept(request).unwrap();
    let work = manager.begin(&run.id, TurnMode::Start).unwrap();
    let attempt = work.attempt.id;
    let worker = run.worker_session_id.clone();
    let rid = run.id.clone();
    manager.store.write(move |db| {
        db.execute("UPDATE attempts SET status='running' WHERE id=?1", [attempt])?;
        db.execute("INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(1,?1,?2,?3,'start','running','authorized','host','boot','token','now')", rusqlite::params![worker,rid,attempt])?;
        Ok(())
    }).unwrap();
    std::fs::write(work.workspace.cwd.join("allowed.txt"), "change").unwrap();
    let scope = AttemptScope {
        id: attempt,
        number: work.attempt.attempt_no,
        run: run.id.clone(),
        repo: run.repo_cwd.clone(),
        branch: work.attempt.branch.clone(),
        mirror: work.id.run.mirror.to_string_lossy().into_owned(),
        base: run.base_sha.clone(),
    };
    (
        tmp,
        manager,
        scope,
        work.workspace.cwd,
        work.workspace.staging,
        work.id.full_ref(),
    )
}

#[test]
fn source_author_and_trailer_survive_forged_worker_config() {
    let (_tmp, manager, scope, cwd, staging, _) = setup();
    let email = format!("{}@{}", "source", "example.invalid");
    git(
        Path::new(&scope.repo),
        &["config", "user.name", "Source Author"],
    );
    git(Path::new(&scope.repo), &["config", "user.email", &email]);
    git(&cwd, &["config", "user.name", "Forged Author"]);
    git(
        &cwd,
        &[
            "config",
            "user.email",
            &format!("{}@{}", "forged", "example.invalid"),
        ],
    );
    let sha = manager.commit_and_stage(&scope, 1, "change", None).unwrap();
    let info = git(&staging, &["show", "-s", "--format=%an%n%ae%n%B", &sha]);
    assert!(
        info.starts_with(&format!("Source Author\n{email}\n")),
        "{info}"
    );
    assert!(info.contains(&format!("Run-Id: {}", scope.run)), "{info}");
}

#[test]
fn crlf_config_output_is_accepted_without_the_line_ending() {
    let (_tmp, manager, scope, _cwd, staging, _) = setup();
    git(
        Path::new(&scope.repo),
        &["config", "user.name", "Source Author\r"],
    );
    let sha = manager.commit_and_stage(&scope, 1, "change", None).unwrap();
    let author = git(&staging, &["show", "-s", "--format=%an", &sha]);
    assert_eq!(author.trim_end_matches('\n'), "Source Author");
}

#[test]
fn missing_identity_is_refused_without_staging() {
    if std::env::var_os("POLYCLAVE_AUTHOR_CONFIG_TEST").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("empty-git-config");
        std::fs::write(&config, "").unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "missing_identity_is_refused_without_staging"])
            .env("POLYCLAVE_AUTHOR_CONFIG_TEST", "1")
            .env("GIT_CONFIG_GLOBAL", config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    for missing in ["user.name", "user.email"] {
        let (_tmp, manager, scope, _cwd, staging, target) = setup();
        git(Path::new(&scope.repo), &["config", "--unset-all", missing]);
        let result = manager.commit_and_stage(&scope, 1, "change", None);
        assert!(
            matches!(
                result,
                Err(Error::Invalid(
                    "Repository git user.name and user.email must be configured before committing"
                ))
            ),
            "{result:?}"
        );
        assert!(git(
            &staging,
            &["for-each-ref", "--format=%(objectname)", &target]
        )
        .is_empty());
    }
}

#[test]
fn empty_and_control_characters_are_refused_without_staging() {
    for (key, value) in [
        ("user.name", ""),
        ("user.email", " \t"),
        ("user.name", "first\nsecond"),
        ("user.email", "first\rsecond"),
    ] {
        let (_tmp, manager, scope, _cwd, staging, target) = setup();
        git(Path::new(&scope.repo), &["config", key, value]);
        let result = manager.commit_and_stage(&scope, 1, "change", None);
        assert!(
            matches!(
                result,
                Err(Error::Invalid(
                    "Repository git user.name and user.email must be configured before committing"
                ))
            ),
            "{result:?}"
        );
        assert!(git(
            &staging,
            &["for-each-ref", "--format=%(objectname)", &target]
        )
        .is_empty());
    }
}
