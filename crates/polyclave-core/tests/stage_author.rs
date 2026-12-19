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

#[cfg(unix)]
#[test]
fn unconfirmed_git_staging_stop_persistently_quarantines_attempt() {
    use std::os::unix::fs::PermissionsExt;

    if std::env::var_os("POLYCLAVE_STAGE_UNCONFIRMED_TEST").is_none() {
        let real_git = polyclave_os::resolve_cli_binary(Path::new("git")).unwrap();
        let wrapper_dir = tempfile::tempdir().unwrap();
        let control_dir = wrapper_dir.path().join("ctrl");
        std::fs::create_dir(&control_dir).unwrap();
        let fake_git = wrapper_dir.path().join("git");
        std::fs::write(
            &fake_git,
            format!(
                r#"#!/bin/sh
is_push=0
for arg in "$@"; do
  if [ "$arg" = "push" ]; then
    is_push=1
    break
  fi
done
if [ "$is_push" = "1" ] && [ -f "{ctrl}/mode" ]; then
  mode=$(cat "{ctrl}/mode")
  if [ "$mode" = "unconfirmed" ]; then
    /bin/sh -c 'trap "" TERM; printf "%s\n" "$$" > "{ctrl}/helper.pid.tmp" && mv "{ctrl}/helper.pid.tmp" "{ctrl}/helper.pid"; exec sleep 300' </dev/null >/dev/null 2>&1 &
    printf '%s\n' "$$" > "{ctrl}/git.pid.tmp" && mv "{ctrl}/git.pid.tmp" "{ctrl}/git.pid"
    while [ ! -f "{ctrl}/proceed" ]; do :; done
    exit 1
  elif [ "$mode" = "ordinary-fail" ]; then
    exit 1
  fi
fi
exec '{real}' "$@"
"#,
                ctrl = control_dir.display(),
                real = real_git.display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake_git, std::fs::Permissions::from_mode(0o700)).unwrap();

        let existing_path = std::env::var_os("PATH").unwrap_or_default();
        let mut new_path = std::ffi::OsString::from(wrapper_dir.path().as_os_str());
        new_path.push(":");
        new_path.push(existing_path);

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "unconfirmed_git_staging_stop_persistently_quarantines_attempt",
            ])
            .env("POLYCLAVE_STAGE_UNCONFIRMED_TEST", &control_dir)
            .env("PATH", new_path)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }
    const SIGKILL: i32 = 9;

    struct KillOnDrop(Vec<i32>);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            for &pid in &self.0 {
                let _ = unsafe { kill(pid, SIGKILL) };
            }
        }
    }

    let control_dir = PathBuf::from(std::env::var_os("POLYCLAVE_STAGE_UNCONFIRMED_TEST").unwrap());

    // 1. Ordinary Git failure stays an ordinary Error::Invalid without quarantine.
    std::fs::write(control_dir.join("mode"), "ordinary-fail").unwrap();
    {
        let (_tmp, manager, scope, _cwd, _staging, _target) = setup();
        let err = manager
            .commit_and_stage(&scope, 1, "ordinary fail", None)
            .unwrap_err();
        assert!(
            matches!(err, Error::Invalid("Host could not stage this Attempt")),
            "expected ordinary Git failure, got {err:?}"
        );
        let (writer_check, mcp_revoked, attempt_status, run_status): (
            Option<String>,
            i64,
            String,
            String,
        ) = manager
            .store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT t.writer_check, t.mcp_revoked, a.status, r.status
                     FROM turns t JOIN attempts a ON a.id=t.attempt_id JOIN runs r ON r.id=t.run_id
                     WHERE t.id=1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?)
            })
            .unwrap();
        assert_eq!(writer_check, None);
        assert_eq!(mcp_revoked, 0);
        assert_eq!(attempt_status, "running");
        assert_eq!(run_status, "running");
    }

    // 2. Unconfirmed Git staging stop persists quarantine on the Attempt.
    std::fs::write(control_dir.join("mode"), "unconfirmed").unwrap();
    let (_tmp, manager, scope, _cwd, _staging, _target) = setup();
    let mut helpers = Vec::new();
    let mut quarantined_confirmed = false;
    for _ in 0..3 {
        let _ = std::fs::remove_file(control_dir.join("git.pid"));
        let _ = std::fs::remove_file(control_dir.join("helper.pid"));
        let _ = std::fs::remove_file(control_dir.join("proceed"));

        let ctrl = control_dir.clone();
        let reaper = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let (git_pid, helper_pid) = loop {
                if let (Ok(g), Ok(h)) = (
                    std::fs::read_to_string(ctrl.join("git.pid")),
                    std::fs::read_to_string(ctrl.join("helper.pid")),
                ) {
                    break (
                        g.trim().parse::<i32>().unwrap(),
                        h.trim().parse::<i32>().unwrap(),
                    );
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "git push wrapper did not report PIDs"
                );
                std::thread::yield_now();
            };
            let (tx, rx) = std::sync::mpsc::channel();
            let waiter = std::thread::spawn(move || {
                let _ = tx.send(());
                let mut status = 0;
                unsafe { waitpid(git_pid, &mut status, 0) }
            });
            rx.recv().unwrap();
            std::fs::write(ctrl.join("proceed"), b"go").unwrap();
            let reaped = waiter.join().unwrap() == git_pid;
            (reaped, helper_pid)
        });

        let result = manager.commit_and_stage(&scope, 1, "unconfirmed stop", None);
        let (reaped, helper_pid) = reaper.join().unwrap();
        helpers.push(helper_pid);
        if reaped {
            assert!(
                matches!(result, Err(Error::ConflictError)),
                "expected ConflictError on unconfirmed Git staging stop, got {result:?}"
            );
            quarantined_confirmed = true;
            break;
        }
        assert!(result.is_err());
    }
    let _cleanup = KillOnDrop(helpers);
    assert!(
        quarantined_confirmed,
        "reaper thread did not trigger ECHILD on git push"
    );

    let (writer_check, mcp_revoked, attempt_status, run_status, run_detail): (
        Option<String>,
        i64,
        String,
        String,
        Option<String>,
    ) = manager
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT t.writer_check, t.mcp_revoked, a.status, r.status, r.detail
                 FROM turns t JOIN attempts a ON a.id=t.attempt_id JOIN runs r ON r.id=t.run_id
                 WHERE t.id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?)
        })
        .unwrap();
    assert_eq!(writer_check.as_deref(), Some("possible"));
    assert_eq!(mcp_revoked, 1);
    assert_eq!(attempt_status, "cancelled");
    assert_eq!(run_status, "needs_review");
    assert!(
        run_detail
            .as_deref()
            .is_some_and(|d| d.contains("quarantined")),
        "{run_detail:?}"
    );

    // Quarantined Attempt is never reused or verified, even after the turn settles.
    assert!(matches!(
        manager.commit_and_stage(&scope, 1, "retry stage", None),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        manager.verified_tip(&scope, &scope.base),
        Err(Error::ConflictError)
    ));
    // While the turn is still running, begin() refuses with BusyError; once the
    // turn ends, Correction is still refused and WorkerChat opens a fresh Attempt.
    assert!(matches!(
        manager.begin(&scope.run, TurnMode::Correction),
        Err(Error::BusyError)
    ));
    manager
        .store
        .write(|db| {
            db.execute(
                "UPDATE turns SET status='interrupted', ended_at='now' WHERE id=1",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        manager.begin(&scope.run, TurnMode::Correction),
        Err(Error::ConflictError)
    ));

    // WorkerChat opens a fresh Attempt rather than reusing the quarantined one.
    let next = manager.begin(&scope.run, TurnMode::WorkerChat).unwrap();
    assert_eq!(next.attempt.attempt_no, 2);
    assert_ne!(next.attempt.id, scope.id);
}
