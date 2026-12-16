use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn startup_sweeps_failed_worktree_but_keeps_recent_and_review_caches() {
    let state = tempfile::tempdir().unwrap();
    let store = polyclave_store::Store::open(state.path().join("polyclave.sqlite")).unwrap();
    let worktrees = state.path().join("worktrees");
    std::fs::create_dir_all(&worktrees).unwrap();
    store.write(move |db| {
        db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','Test','codex_cli','[]','now');
            INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub','/repo','p','default','now');
            INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t','hub','/repo','Test','{}','explicit_user','active','now','now');")?;
        for (id, status) in [("r00000001", "failed"), ("r00000002", "done"), ("r00000003", "needs_review")] {
            let path = worktrees.join(format!("{id}-a1"));
            std::fs::create_dir_all(&path).unwrap();
            polyclave_core::worktree::create_build_cache(worktrees.parent().unwrap(),&path,&path.join("target"),&[("data",b"cache")]).unwrap();
            std::fs::create_dir(path.join("dist")).unwrap();
            std::fs::write(path.join("dist/only-result"),b"keep").unwrap();
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES(?1,'Worker','worker','/repo','p','default','now')", [id])?;
            db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES(?1,'t','hub',?1,?1,'/repo','codex','do','/mirror','main','base',?2,'now','now')", rusqlite::params![id, status])?;
            db.execute("INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at) VALUES(?1,1,'agent/run/a1',?2,'completed','now')", rusqlite::params![id, path.to_str().unwrap()])?;
        }
        db.execute("UPDATE runs SET updated_at='2001-01-01' WHERE id IN ('r00000001','r00000003')",[])?;
        Ok(())
    }).unwrap();
    drop(store);
    let mut daemon = Daemon(
        Command::new(env!("CARGO_BIN_EXE_polyclaved"))
            .env("POLYCLAVE_STATE_DIR", state.path())
            .env("POLYCLAVE_PORT", "0")
            .env_remove("POLYCLAVE_PRINT_TOKEN")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = daemon.0.stdout.take().unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = sender.send(result);
    });
    let line = receiver
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("daemon startup timed out")
        .unwrap();
    assert!(
        line.starts_with("http://127.0.0.1:"),
        "daemon did not start: {line}"
    );
    let stderr = daemon.0.stderr.take().unwrap();
    let (sweep_sender, sweep_receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.starts_with("build cache sweep complete:") {
                let _ = sweep_sender.send(());
                break;
            }
        }
    });
    sweep_receiver
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("background sweep timed out");
    assert!(!state.path().join("worktrees/r00000001-a1/target").exists());
    assert_eq!(
        std::fs::read(state.path().join("worktrees/r00000001-a1/dist/only-result")).unwrap(),
        b"keep"
    );
    assert!(state.path().join("worktrees/r00000002-a1/target").exists());
    assert!(state.path().join("worktrees/r00000003-a1/target").exists());
}
