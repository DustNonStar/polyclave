use super::*;
use crate::runs::reclaim::Step;
use std::{fs, process::Command, time::SystemTime};

fn git(dir: &Path, args: &[&str]) -> String {
    // As in production, no setting of the host applies: Git for Windows would
    // rewrite line endings.
    let out = Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            // After a commit Git starts maintenance in the background. Its lock
            // file in the worktree would keep that worktree in some passes.
            "-c",
            "maintenance.auto=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A settled Run of a real Attempt: its Worker committed, pushed to staging,
/// and the host took the commit into the mirror.
struct Finished {
    _dir: tempfile::TempDir,
    state: PathBuf,
    store: Store,
    runs: RunManager,
    run: String,
    worktree: PathBuf,
    result: String,
}

fn finished() -> Finished {
    finished_with(|_| {})
}

fn finished_with(base: impl Fn(&Path)) -> Finished {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical_real_path(dir.path()).unwrap();
    let (state, repo) = (root.join("state"), root.join("repo"));
    fs::create_dir(&state).unwrap();
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main", "--template="]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    fs::create_dir(repo.join("dir")).unwrap();
    fs::write(repo.join("dir/source"), "source\n").unwrap();
    fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
    fs::write(repo.join("run.sh"), "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(repo.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("dir/source", repo.join("link")).unwrap();
    }
    git(&repo, &["add", "."]);
    base(&repo);
    git(&repo, &["commit", "-m", "base"]);
    let store = Store::open(state.join("db")).unwrap();
    let repo_cwd = repo.to_str().unwrap().to_owned();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','Test','codex_cli','[]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'p','default','now')",
                [repo_cwd],
            )?;
            Ok(())
        })
        .unwrap();
    let runs = RunManager::new(store.clone(), Arc::new(MirrorManager::new(&state).unwrap()));
    let (run, worktree, result) = attempt(&runs, &store, &repo, "first", None);
    Finished {
        _dir: dir,
        state,
        store,
        runs,
        run,
        worktree,
        result,
    }
}

fn attempt(
    runs: &RunManager,
    store: &Store,
    repo: &Path,
    request: &str,
    ticket: Option<String>,
) -> (String, PathBuf, String) {
    let (run, _) = runs
        .accept(RunRequest {
            hub_session_id: "hub".into(),
            request_id: request.into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: repo.to_path_buf(),
            instructions: "change".into(),
            base_branch: "main".into(),
            ticket_id: ticket,
            review_only: false,
        })
        .unwrap();
    let work = runs.begin(&run.id, TurnMode::Start).unwrap();
    let worktree = work.workspace.cwd.clone();
    fs::write(worktree.join("dir/source"), "changed\n").unwrap();
    fs::write(worktree.join("added"), "added\n").unwrap();
    git(&worktree, &["add", "."]);
    let trailer = format!("Run-Id: {}", run.id);
    git(&worktree, &["commit", "--trailer", &trailer, "-m", "work"]);
    let spec = format!("HEAD:{}", work.id.full_ref());
    git(&worktree, &["push", "polyclave-staging", &spec]);
    let result = git(&worktree, &["rev-parse", "HEAD"]);
    assert!(matches!(
        runs.git.reconcile(&work.id),
        BranchCheck::Present { .. }
    ));
    let (id, sha, attempt) = (run.id.clone(), result.clone(), work.attempt.id);
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,writer_check,started_at)
                 SELECT worker_session_id,id,?2,'start','completed','authorized','h','boot',id,'exit','excluded','now' FROM runs WHERE id=?1",
                params![id, attempt],
            )?;
            db.execute("UPDATE attempts SET status='completed' WHERE id=?1", [attempt])?;
            db.execute(
                "UPDATE runs SET status='done',result_sha=?2,accepted_attempt_id=?3,updated_at='2001-01-01' WHERE id=?1",
                params![id, sha, attempt],
            )?;
            db.execute(
                "UPDATE tickets SET status='done',updated_at='2001-01-01' WHERE id=(SELECT ticket_id FROM runs WHERE id=?1)",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    (run.id, worktree, result)
}

impl Finished {
    fn proof(&self) -> std::result::Result<(), Kept> {
        self.runs.prove_worktree(&self.run, 1).unwrap()
    }

    fn sql(&self, statement: &str) {
        let statement = statement.to_owned();
        self.store
            .write(move |db| {
                db.execute_batch(&statement)?;
                Ok(())
            })
            .unwrap();
    }

    fn mirror(&self) -> PathBuf {
        let repo = PathBuf::from(self.runs.get(&self.run).unwrap().repo_cwd);
        self.runs.git.mirror_path(&repo)
    }
}

#[test]
fn a_worktree_equal_to_its_result_is_recoverable_and_the_check_changes_nothing() {
    let f = finished();
    let index = fs::read(f.worktree.join(".git/index")).unwrap();
    fs::create_dir(f.worktree.join("empty")).unwrap();
    assert_eq!(f.proof(), Ok(()));
    assert_eq!(fs::read(f.worktree.join(".git/index")).unwrap(), index);
    assert!(f.worktree.join("added").exists());
    assert!(f.state.join("worktrees").is_dir());
}

#[test]
fn each_difference_keeps_the_worktree() {
    type Change = fn(&Path);
    let changes: &[(&str, Kept, Change)] = &[
        ("untracked", Kept::ExtraFile, |w| {
            fs::write(w.join("notes"), "only copy").unwrap()
        }),
        ("ignored", Kept::ExtraFile, |w| {
            fs::write(w.join("dir/run.log"), "only copy").unwrap()
        }),
        ("modified", Kept::Changed, |w| {
            fs::write(w.join("added"), "more\n").unwrap()
        }),
        ("deleted", Kept::MissingFile, |w| {
            fs::remove_file(w.join("added")).unwrap()
        }),
        ("assume-unchanged", Kept::Changed, |w| {
            git(w, &["update-index", "--assume-unchanged", "added"]);
            fs::write(w.join("added"), "hidden\n").unwrap();
        }),
        ("skip-worktree", Kept::MissingFile, |w| {
            git(w, &["update-index", "--skip-worktree", "added"]);
            fs::remove_file(w.join("added")).unwrap();
        }),
        ("staged then restored", Kept::UnsavedObjects, |w| {
            fs::write(w.join("added"), "staged only\n").unwrap();
            git(w, &["add", "added"]);
            fs::write(w.join("added"), "added\n").unwrap();
        }),
        ("stash", Kept::UnsavedObjects, |w| {
            fs::write(w.join("added"), "stashed\n").unwrap();
            git(w, &["stash"]);
        }),
        ("local commit on a branch", Kept::UnsavedObjects, |w| {
            git(w, &["commit", "--allow-empty", "-m", "local only"]);
            git(w, &["branch", "kept-aside"]);
            git(w, &["reset", "--hard", "HEAD~1"]);
        }),
        ("nested repository", Kept::NestedRepository, |w| {
            git(&w.join("dir"), &["init", "--template="]);
        }),
        ("a file in .git", Kept::GitState, |w| {
            fs::write(w.join(".git/notes"), "only copy").unwrap()
        }),
        ("a file among the refs", Kept::GitState, |w| {
            fs::write(w.join(".git/refs/notes"), "only copy").unwrap()
        }),
        ("a loose object with other content", Kept::GitState, |w| {
            let loose = |file: &str| {
                let oid = git(w, &["rev-parse", &format!("HEAD:{file}")]);
                w.join(".git/objects").join(&oid[..2]).join(&oid[2..])
            };
            let (added, other) = (loose("added"), loose("dir/source"));
            fs::remove_file(&added).unwrap();
            fs::copy(other, added).unwrap();
        }),
        ("objects of another folder", Kept::GitState, |w| {
            fs::create_dir_all(w.join(".git/objects/info")).unwrap();
            fs::write(w.join(".git/objects/info/alternates"), "elsewhere\n").unwrap();
        }),
        ("an index of a pack without them", Kept::GitState, |w| {
            fs::create_dir_all(w.join(".git/objects/pack")).unwrap();
            fs::write(w.join(".git/objects/pack/pack-0.rev"), "only copy").unwrap();
        }),
        ("repository spelled .GIT", Kept::GitState, |w| {
            fs::rename(w.join(".git"), w.join(".GIT")).unwrap();
        }),
        ("gitdir elsewhere", Kept::GitState, |w| {
            fs::rename(w.join(".git"), w.with_extension("gitdir")).unwrap();
            fs::write(w.join(".git"), "gitdir: elsewhere").unwrap();
        }),
    ];
    for (name, expected, change) in changes {
        let f = finished();
        assert_eq!(f.proof(), Ok(()), "{name}");
        change(&f.worktree);
        assert_eq!(f.proof(), Err(*expected), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn file_types_and_the_executable_bit_are_compared() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    type Change = fn(&Path);
    let changes: &[(&str, Change)] = &[
        ("mode", |w| {
            fs::set_permissions(w.join("run.sh"), fs::Permissions::from_mode(0o644)).unwrap()
        }),
        ("retargeted link", |w| {
            fs::remove_file(w.join("link")).unwrap();
            symlink("added", w.join("link")).unwrap();
        }),
        ("link replaced by its target", |w| {
            fs::remove_file(w.join("link")).unwrap();
            fs::write(w.join("link"), "dir/source").unwrap();
        }),
        ("file replaced by a link to equal content", |w| {
            fs::write(w.with_extension("same"), "added\n").unwrap();
            fs::remove_file(w.join("added")).unwrap();
            symlink(w.with_extension("same"), w.join("added")).unwrap();
        }),
    ];
    for (name, change) in changes {
        let f = finished();
        change(&f.worktree);
        assert_eq!(f.proof(), Err(Kept::Changed), "{name}");
    }
}

/// Git in the worktree would run these. The proof runs no Git there.
#[cfg(unix)]
#[test]
fn hooks_filters_and_monitors_of_the_worktree_never_run() {
    let f = finished();
    let sentinel = f.state.join("ran");
    let command = format!("touch '{}'", sentinel.display());
    for key in [
        "core.fsmonitor",
        "filter.x.clean",
        "filter.x.smudge",
        "filter.x.process",
        "diff.x.textconv",
    ] {
        git(&f.worktree, &["config", key, &command]);
    }
    fs::create_dir(f.worktree.join(".git/info")).unwrap();
    fs::write(f.worktree.join(".git/info/attributes"), "* filter=x\n").unwrap();
    assert_eq!(f.proof(), Err(Kept::GitState));
    fs::remove_dir_all(f.worktree.join(".git/info")).unwrap();
    assert_eq!(f.proof(), Ok(()));
    assert!(!sentinel.exists());
}

#[test]
fn a_submodule_keeps_the_worktree() {
    let f = finished_with(|repo| {
        let oid = "1234567890123456789012345678901234567890";
        git(
            repo,
            &["update-index", "--add", "--cacheinfo", "160000", oid, "sub"],
        );
    });
    assert_eq!(f.proof(), Err(Kept::Submodule));
}

#[test]
fn an_unsettled_run_and_a_possible_writer_keep_the_worktree() {
    let f = finished();
    for (change, expected, restore) in [
        (
            "UPDATE runs SET status='needs_review'",
            Kept::NotFinished,
            "UPDATE runs SET status='done'",
        ),
        (
            "UPDATE runs SET status='interrupted'",
            Kept::NotFinished,
            "UPDATE runs SET status='done'",
        ),
        (
            "UPDATE attempts SET status='prepared'",
            Kept::NotFinished,
            "UPDATE attempts SET status='completed'",
        ),
        (
            "UPDATE turns SET writer_check='possible'",
            Kept::WriterPossible,
            "UPDATE turns SET writer_check='excluded'",
        ),
        (
            "UPDATE turns SET end_reason=NULL",
            Kept::WriterPossible,
            "UPDATE turns SET end_reason='exit'",
        ),
    ] {
        f.sql(change);
        assert_eq!(f.proof(), Err(expected), "{change}");
        f.sql(restore);
        assert_eq!(f.proof(), Ok(()), "{change}");
    }
}

#[test]
fn a_failed_run_without_a_result_is_recoverable_only_as_a_commit_of_the_mirror() {
    let f = finished();
    f.sql("UPDATE runs SET status='failed',result_sha=NULL,accepted_attempt_id=NULL");
    assert_eq!(f.proof(), Ok(()), "the tip of the Attempt branch");
    fs::write(f.worktree.join("added"), "uncommitted\n").unwrap();
    assert_eq!(f.proof(), Err(Kept::Changed));
    fs::write(f.worktree.join("added"), "added\n").unwrap();
    // Without the mirror branch, neither the files nor the commit are there.
    let branch = format!("refs/heads/agent/{}/a1", f.run);
    git(&f.mirror(), &["update-ref", "-d", &branch]);
    assert_eq!(f.proof(), Err(Kept::ExtraFile));
}

#[test]
fn a_missing_or_damaged_mirror_keeps_the_worktree() {
    let f = finished();
    f.sql("UPDATE runs SET result_sha='0123456789012345678901234567890123456789'");
    assert_eq!(f.proof(), Err(Kept::MissingCommit));
    let result = format!("UPDATE runs SET result_sha='{}'", f.result);
    f.sql(&result);
    assert_eq!(f.proof(), Ok(()));

    // Damage a blob that the worktree itself matches: only reading it tells.
    let mirror = f.mirror();
    let blob = git(&mirror, &["rev-parse", &format!("{}:added", f.result)]);
    let loose = mirror.join("objects").join(&blob[..2]).join(&blob[2..]);
    if !loose.is_file() {
        // The fetch kept a pack. Unpack it, so that one object can be damaged.
        for entry in fs::read_dir(mirror.join("objects/pack")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "pack") {
                let moved = f.state.join("moved.pack");
                fs::rename(&path, &moved).unwrap();
                let status = Command::new("git")
                    .arg("-C")
                    .arg(&mirror)
                    .args(["unpack-objects", "-q"])
                    .stdin(fs::File::open(moved).unwrap())
                    .status()
                    .unwrap();
                assert!(status.success());
            }
        }
    }
    let mut permissions = fs::metadata(&loose).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&loose, permissions).unwrap();
    fs::write(&loose, "damaged").unwrap();
    assert_eq!(f.proof(), Err(Kept::MirrorIncomplete));
}

impl Finished {
    fn pass_with(&self, runs: &RunManager, reached: &dyn Fn(Step)) -> BuildDirSweep {
        runs.reclaim_worktrees(SystemTime::now(), None, reached)
            .unwrap()
    }

    fn pass(&self) -> BuildDirSweep {
        self.pass_with(&self.runs, &|_| {})
    }

    /// The receipts the host holds for worktrees.
    fn receipts(&self) -> Vec<PathBuf> {
        fs::read_dir(self.state.join("cache-owners"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains(".tree"))
            .collect()
    }

    fn quarantines(&self) -> usize {
        self.receipts().iter().filter(|p| p.is_dir()).count()
    }

    fn restarted(&self) -> RunManager {
        RunManager::new(
            Store::open(self.state.join("db")).unwrap(),
            Arc::new(MirrorManager::new(&self.state).unwrap()),
        )
    }

    fn repo(&self) -> PathBuf {
        self.runs.get(&self.run).unwrap().repo_cwd.into()
    }
}

fn kept(sweep: &BuildDirSweep) -> Vec<(&str, usize)> {
    sweep.kept.iter().map(|(k, v)| (*k, *v)).collect()
}

/// `hours` before now, as the ledger writes a time.
fn ago(table: &str, hours: u32) -> String {
    format!("UPDATE {table} SET updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now','-{hours} hours')")
}

#[test]
fn a_due_worktree_is_removed_with_its_receipt_and_the_rows_stay() {
    let f = finished();
    let mirror = f.mirror();
    f.sql(&format!(
        "UPDATE runs SET result_source='agent';
         INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
         SELECT run_id,attempt_id,id,1,json_object('sha','{}'),'now' FROM turns",
        f.result
    ));
    let sweep = f.pass();
    assert_eq!((sweep.eligible, sweep.removed), (1, 1), "{sweep:?}");
    assert!(sweep.bytes > 0 && sweep.kept.is_empty(), "{sweep:?}");
    assert!(!f.worktree.exists() && f.receipts().is_empty());
    assert_eq!(f.runs.get(&f.run).unwrap().status, RunStatus::Done);
    assert_eq!(git(&mirror, &["worktree", "list"]).lines().count(), 1);
    assert_eq!(f.pass(), BuildDirSweep::default());

    // A revision needs the mirror only.
    f.sql("UPDATE tickets SET status='active',max_runs=4");
    let revision = f.runs.begin_revision(&f.run).unwrap();
    assert_eq!(
        fs::read_to_string(revision.workspace.cwd.join("added")).unwrap(),
        "added\n"
    );
}

#[test]
fn retention_counts_from_the_ticket_and_run_ends() {
    let f = finished();
    for (changes, reason) in [
        (
            vec!["UPDATE tickets SET status='active'".into()],
            "open_ticket",
        ),
        (
            vec!["UPDATE tickets SET status='blocked_on_user'".into()],
            "open_ticket",
        ),
        (vec![ago("tickets", 23)], "not_due"),
        (
            vec![
                "UPDATE runs SET status='failed'".into(),
                ago("runs", 6 * 24),
            ],
            "not_due",
        ),
        (
            vec![
                "UPDATE tickets SET status='cancelled'".into(),
                ago("runs", 6 * 24),
            ],
            "not_due",
        ),
        (
            vec![
                "UPDATE attempts SET status='superseded'".into(),
                ago("runs", 6 * 24),
            ],
            "not_due",
        ),
        (
            vec!["UPDATE runs SET status='needs_review'".into()],
            "not_finished",
        ),
        (
            vec!["UPDATE turns SET writer_check='possible'".into()],
            "writer_possible",
        ),
    ] {
        for change in &changes {
            f.sql(change);
        }
        let sweep = f.pass();
        assert_eq!(kept(&sweep), [(reason, 1)], "{changes:?}");
        assert_eq!((sweep.eligible, sweep.removed), (0, 0), "{changes:?}");
        assert!(f.worktree.join("added").exists());
        f.sql(
            "UPDATE tickets SET status='done',updated_at='2001-01-01';
             UPDATE runs SET status='done',updated_at='2001-01-01';
             UPDATE attempts SET status='completed';
             UPDATE turns SET writer_check='excluded'",
        );
    }
    // Unsuccessful work is due a week after its Run ended.
    f.sql("UPDATE runs SET status='failed'");
    f.sql(&ago("runs", 8 * 24));
    assert_eq!(f.pass().removed, 1);
}

#[test]
fn an_unmarked_worktree_needs_approval() {
    let f = finished();
    for receipt in f.receipts() {
        fs::remove_file(receipt).unwrap();
    }
    let sweep = f.pass();
    assert_eq!(kept(&sweep), [("needs_approval", 1)]);
    assert_eq!((sweep.eligible, sweep.removed), (0, 0));
    assert!(f.worktree.join("added").exists());
}

#[test]
fn a_live_run_or_a_busy_gate_keeps_the_worktree() {
    let f = finished();
    let jobs = Mutex::new(crate::runner::Active::from([(
        f.run.clone(),
        Arc::new(AtomicBool::new(false)),
    )]));
    let live = f
        .runs
        .reclaim_worktrees(SystemTime::now(), Some(&jobs), &|_| {})
        .unwrap();
    assert_eq!(kept(&live), [("live", 1)]);
    let busy = f.runs.with_project_delete(|| Ok(f.pass())).unwrap();
    assert_eq!(kept(&busy), [("busy", 1)]);
    assert!(f.worktree.join("added").exists());
}

/// Before the move, and after it through a directory a writer still holds.
#[test]
fn a_file_written_after_the_first_proof_keeps_the_worktree() {
    for at in [Step::Proven, Step::Moved] {
        let f = finished();
        let sweep = f.pass_with(&f.runs, &|step| {
            if step != at {
                return;
            }
            let dir = match step {
                Step::Proven => f.worktree.clone(),
                _ => f.receipts().into_iter().find(|p| p.is_dir()).unwrap(),
            };
            fs::write(dir.join("late"), "only copy").unwrap();
        });
        assert_eq!(kept(&sweep), [("extra_file", 1)], "{at:?}");
        assert_eq!(sweep.removed, 0, "{at:?}");
        assert_eq!(
            fs::read_to_string(f.worktree.join("late")).unwrap(),
            "only copy"
        );
        assert_eq!(f.quarantines(), 0, "{at:?}");
    }
}

#[test]
fn a_replaced_worktree_is_kept() {
    let f = finished();
    let original = f.state.join("original");
    fs::rename(&f.worktree, &original).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&original, &f.worktree).unwrap();
        assert_eq!(kept(&f.pass()), [("replaced", 1)]);
        assert!(f.worktree.is_symlink() && original.join("added").exists());
        fs::remove_file(&f.worktree).unwrap();
    }
    // Another directory with the same content is not the marked one.
    git(
        &f.state,
        &[
            "clone",
            "-q",
            original.to_str().unwrap(),
            f.worktree.to_str().unwrap(),
        ],
    );
    assert_eq!(kept(&f.pass()), [("replaced", 1)]);
    assert!(f.worktree.join("added").exists() && original.join("added").exists());
}

/// A stop between each pair of steps, and what a new daemon makes of it.
#[test]
fn a_stopped_removal_is_finished_or_undone_after_a_restart() {
    for (stopped, dirty) in [
        ("proven", false),
        ("moved", false),
        ("moved", true),
        ("marked", false),
        ("mid_deletion", false),
        ("before_receipt", false),
    ] {
        let f = finished();
        let at = match stopped {
            "proven" => Step::Proven,
            "moved" => Step::Moved,
            _ => Step::Marked,
        };
        let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            f.pass_with(&f.runs, &|step| assert!(step != at, "stop"))
        }));
        assert!(interrupted.is_err(), "{stopped}");
        let quarantine = f.receipts().into_iter().find(|p| p.is_dir());
        assert_eq!(quarantine.is_some(), stopped != "proven", "{stopped}");
        if let Some(dir) = &quarantine {
            match stopped {
                "mid_deletion" => fs::remove_file(dir.join("added")).unwrap(),
                "before_receipt" => fs::remove_dir_all(dir).unwrap(),
                _ => {}
            }
            if dirty {
                fs::write(dir.join("late"), "only copy").unwrap();
            }
        }
        let sweep = f.pass_with(&f.restarted(), &|_| {});
        if dirty {
            assert_eq!(kept(&sweep), [("extra_file", 1)]);
            assert!(f.worktree.join("late").exists());
        } else {
            assert_eq!(sweep.removed, 1, "{stopped}: {sweep:?}");
            assert!(!f.worktree.exists() && f.receipts().is_empty(), "{stopped}");
        }
        assert_eq!(f.quarantines(), 0, "{stopped}");
    }
}

#[test]
fn another_run_of_the_same_ticket_is_judged_on_its_own() {
    let f = finished();
    f.sql("UPDATE tickets SET status='active',max_runs=4");
    let ticket = f.runs.get(&f.run).unwrap().ticket_id;
    let (second, worktree, _) = attempt(&f.runs, &f.store, &f.repo(), "second", Some(ticket));
    f.sql(&format!(
        "UPDATE runs SET status='running' WHERE id='{second}'"
    ));
    assert_eq!(kept(&f.pass()), [("open_ticket", 2)]);

    // Waiting for a decision keeps its own worktree only.
    f.sql(&format!(
        "UPDATE runs SET status='needs_review' WHERE id='{second}'"
    ));
    let sweep = f.pass();
    assert_eq!(kept(&sweep), [("not_finished", 1)]);
    assert_eq!(sweep.removed, 1);
    assert!(!f.worktree.exists() && worktree.join("added").exists());
}

#[test]
fn an_uncommitted_change_and_a_missing_mirror_commit_keep_a_due_worktree() {
    let f = finished();
    fs::write(f.worktree.join("added"), "uncommitted\n").unwrap();
    assert_eq!(kept(&f.pass()), [("changed", 1)]);
    fs::write(f.worktree.join("added"), "added\n").unwrap();
    f.sql("UPDATE runs SET result_sha='0123456789012345678901234567890123456789'");
    assert_eq!(kept(&f.pass()), [("missing_commit", 1)]);
    assert!(f.worktree.join("added").exists());
}

/// Branch cleanup deletes these refs after a confirmed merge, at any time.
fn drop_run_refs(f: &Finished) {
    let mirror = f.mirror();
    for name in [
        format!("refs/heads/agent/{}/a1", f.run),
        format!("refs/bases/{}", f.run),
    ] {
        git(&mirror, &["update-ref", "-d", &name]);
    }
}

fn prune(mirror: &Path) {
    git(mirror, &["gc", "--quiet", "--prune=now"]);
}

#[test]
fn a_reclaimed_result_outlives_the_refs_of_its_run() {
    for at in [Step::Proven, Step::Moved, Step::Marked] {
        let f = finished();
        let mirror = f.mirror();
        let sweep = f.pass_with(&f.runs, &|step| {
            if step == at {
                drop_run_refs(&f);
                // Before the ref is written, nothing keeps the commit.
                if at != Step::Proven {
                    prune(&mirror);
                }
            }
        });
        assert_eq!(sweep.removed, 1, "{at:?}: {sweep:?}");
        let name = format!("refs/reclaimed/{}/a1", f.run);
        assert_eq!(git(&mirror, &["rev-parse", &name]), f.result);
        prune(&mirror);
        let clean = f.state.join("clean");
        let paths = [mirror.to_str().unwrap(), clean.to_str().unwrap()];
        git(
            &f.state,
            &["clone", "-q", "--no-checkout", paths[0], paths[1]],
        );
        git(&clean, &["checkout", "-q", &f.result]);
        assert_eq!(fs::read_to_string(clean.join("added")).unwrap(), "added\n");
    }
}

#[test]
fn without_the_reclaimed_ref_there_is_no_removal() {
    // Pruned before the ref is written.
    let f = finished();
    let sweep = f.pass_with(&f.runs, &|step| {
        if step == Step::Proven {
            drop_run_refs(&f);
            prune(&f.mirror());
        }
    });
    assert_eq!(kept(&sweep), [("reference_failed", 1)]);
    assert_eq!((sweep.eligible, sweep.removed), (1, 0));
    assert!(f.worktree.join("added").exists());

    // Gone before the second proof, though the Run's own refs remain.
    let f = finished();
    let name = format!("refs/reclaimed/{}/a1", f.run);
    let sweep = f.pass_with(&f.runs, &|step| {
        if step == Step::Moved {
            git(&f.mirror(), &["update-ref", "-d", &name]);
        }
    });
    assert_eq!(kept(&sweep), [("missing_commit", 1)]);
    assert!(f.worktree.join("added").exists());
    assert_eq!(f.quarantines(), 0);
    assert_eq!(f.pass().removed, 1);
}

#[test]
fn a_pass_reads_a_whole_mirror_once() {
    let f = finished();
    let (_, second, _) = attempt(&f.runs, &f.store, &f.repo(), "second", None);
    let mirror = f.mirror();
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counted, of) = (reads.clone(), mirror.into_os_string());
    let git = f.runs.git.with_git_output(move |mut command| {
        let args: Vec<_> = command.get_args().collect();
        if args.contains(&of.as_os_str()) && args.contains(&std::ffi::OsStr::new("fsck")) {
            counted.fetch_add(1, Ordering::SeqCst);
        }
        Ok(command.output()?)
    });
    let runs = RunManager::new(f.store.clone(), Arc::new(git));
    let sweep = f.pass_with(&runs, &|_| {});
    assert_eq!(sweep.removed, 2, "{sweep:?}");
    assert!(!f.worktree.exists() && !second.exists());
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[test]
fn a_busy_worktree_does_not_hide_a_failed_one() {
    let f = finished();
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        f.pass_with(&f.runs, &|step| assert!(step != Step::Marked, "stop"))
    }));
    assert!(interrupted.is_err());
    attempt(&f.runs, &f.store, &f.repo(), "second", None);
    let busy = f.runs.with_project_delete(|| Ok(f.pass())).unwrap();
    assert_eq!(kept(&busy), [("busy", 1)]);
    assert!(busy.only_interrupted(), "{busy:?}");

    // Another interrupted removal, of a directory that was replaced.
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        f.pass_with(&f.runs, &|step| assert!(step != Step::Marked, "stop"))
    }));
    assert!(interrupted.is_err());
    let claimed = f.receipts().into_iter().find(|p| p.is_dir()).unwrap();
    fs::rename(&claimed, f.state.join("elsewhere")).unwrap();
    fs::create_dir(&claimed).unwrap();
    attempt(&f.runs, &f.store, &f.repo(), "third", None);
    let sweep = f.runs.with_project_delete(|| Ok(f.pass())).unwrap();
    assert_eq!(kept(&sweep), [("busy", 1), ("removal_failed", 1)]);
    assert!(!sweep.only_interrupted(), "{sweep:?}");
}

#[test]
fn unmarked_names_are_logged_again_only_when_they_change() {
    let f = finished();
    let (one, two) = (vec!["a-a1".to_owned()], vec!["b-a1".to_owned()]);
    assert!(f.runs.unmarked_changed(&one).unwrap());
    assert!(!f.runs.unmarked_changed(&one).unwrap());
    assert!(f.runs.unmarked_changed(&two).unwrap());
    // A new daemon logs them once more.
    assert!(f.restarted().unmarked_changed(&two).unwrap());
}
