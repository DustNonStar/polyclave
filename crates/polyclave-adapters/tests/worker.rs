use polyclave_adapters::{
    agy_acp_worker, claude_args, claude_worker, codex_args, codex_worker, dsh_args,
    dsh_args_with_patch, dsh_args_with_patches, dsh_split_provider_model, dsh_worker,
    dsh_worker_from, parse_agy, parse_claude, parse_codex, parse_dsh, prepare_hub_home_from,
    prepare_isolated_home_from, render_dsh_patch_yaml, render_dsh_patch_yaml_for_profile,
    render_dsh_patch_yaml_with_effort, tmp_dsh_patch_path, vendor_capabilities, Error,
    McpInjection, WorkerContext, WorkerIsolation, ALL_VENDORS,
};
use polyclave_proto::{AgentEvent, ReasoningEffort, Vendor};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[test]
fn codex_home_copies_only_the_existing_auth_file() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(source.join("auth.json"), "{}").unwrap();
    std::fs::write(source.join("config.toml"), "ignored").unwrap();
    std::fs::write(source.join("other"), "ignored").unwrap();
    let home = prepare_isolated_home_from(&state, Vendor::Codex, Some(&source)).unwrap();
    let mut entries: Vec<_> = std::fs::read_dir(home)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    entries.sort();
    assert_eq!(entries, ["auth.json", "skills"]);
}

#[test]
fn worker_reasoning_effort_preserves_existing_arguments() {
    polyclave_adapters::set_claude_keychain_disabled(true);
    use polyclave_proto::ReasoningEffort;

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for path in [&state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(path).unwrap();
    }
    let executable = dir
        .path()
        .join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 21,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: Some(ReasoningEffort::Max),
        codex_service_tier: None,
        thread: None,
    };
    let dsh_custom = dsh_worker(
        &WorkerContext {
            model: Some("custom"),
            codex_service_tier: None,
            ..ctx
        },
        Some(&MockWorkerIsolation),
    )
    .unwrap();
    let dsh_custom_strs: Vec<_> = dsh_custom
        .args
        .iter()
        .map(|s| s.to_str().unwrap())
        .collect();
    assert!(!dsh_custom_strs.contains(&"--model"));
    assert_eq!(&dsh_custom_strs[..3], ["--profile", "headless", "--patch"]);
    let patch_path = tmp_dsh_patch_path(&state, 21);
    let json_idx = dsh_custom_strs.iter().position(|a| *a == "--json").unwrap();
    assert_eq!(
        &dsh_custom_strs[json_idx - 2..json_idx],
        ["--patch", patch_path.to_str().unwrap()]
    );
    let patch_yaml = std::fs::read_to_string(&patch_path).unwrap();
    assert!(patch_yaml.contains("- id: credentials\n  disabled: false\n"));
    assert!(patch_yaml.contains("id: agent-default-model"));
    assert!(patch_yaml.contains("provider: deepseek-official"));
    assert!(patch_yaml.contains("model: \"custom\""));
    assert!(patch_yaml.contains("id: mcp-polyclave"));
    std::fs::remove_file(&patch_path).unwrap();
    for (build, effort_flag) in [
        (
            codex_worker as fn(&WorkerContext<'_>) -> Result<_, Error>,
            Some(["-c", r#"model_reasoning_effort="xhigh""#]),
        ),
        (
            |ctx| claude_worker(ctx, Uuid::nil(), Some(&MockWorkerIsolation)),
            Some(["--effort", "max"]),
        ),
        (
            |ctx| agy_acp_worker(ctx, Path::new("polyclaved"), Some(&MockWorkerIsolation)),
            None,
        ),
        (|ctx| dsh_worker(ctx, Some(&MockWorkerIsolation)), None),
    ] {
        let config = state.join("tmp/mcp-turn-21.json");
        let dsh_patch = tmp_dsh_patch_path(&state, 21);
        let mut actual = build(&ctx).unwrap().args;
        for tmp_file in [&config, &dsh_patch] {
            if tmp_file.exists() {
                std::fs::remove_file(tmp_file).unwrap();
            }
        }
        let expected = build(&WorkerContext {
            reasoning_effort: None,
            codex_service_tier: None,
            ..ctx
        })
        .unwrap()
        .args;
        for tmp_file in [&config, &dsh_patch] {
            if tmp_file.exists() {
                std::fs::remove_file(tmp_file).unwrap();
            }
        }
        if let Some(flag) = effort_flag {
            let index = actual.windows(2).position(|pair| pair == flag).unwrap();
            if let Some(separator) = actual.iter().position(|arg| arg == "--") {
                assert!(index < separator);
            }
            actual.drain(index..index + 2);
        }
        assert_eq!(actual, expected);
    }
}

#[test]
fn codex_worker_uses_private_attempt_temp_dir() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for path in [&state, &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(path).unwrap();
    }
    let executable = dir
        .path()
        .join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 22,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let work = polyclave_os::canonical_real_path(&work).unwrap();
    let stage = polyclave_os::canonical_real_path(&stage).unwrap();
    let temp = stage.join("polyclave-tmp");
    for _ in 0..2 {
        let cmd = codex_worker(&ctx).unwrap();
        assert!(temp.is_dir());
        let roots = cmd
            .args
            .iter()
            .filter_map(|arg| arg.to_str())
            .filter_map(|arg| arg.strip_prefix("sandbox_workspace_write.writable_roots="))
            .collect::<Vec<_>>();
        assert_eq!(roots.len(), 1);
        let roots: Vec<PathBuf> = serde_json::from_str(roots[0]).unwrap();
        assert_eq!(roots, vec![work.clone(), temp.clone()]);
        assert!(!roots.contains(&stage));
        for key in ["TMPDIR", "TMP", "TEMP"] {
            let values: Vec<_> = cmd.env.iter().filter(|(k, _)| k == key).collect();
            assert_eq!(values.len(), 1);
            assert_eq!(Path::new(&values[0].1), temp);
        }
    }
}

#[test]
fn vendor_args_do_not_enable_user_configuration_or_disable_claude_tools() {
    let paths: Vec<_> = ["worktree", "staging"]
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let args = codex_args(
        &paths,
        "http://127.0.0.1:4310/mcp",
        Some("model"),
        Some("native-thread"),
    )
    .unwrap();
    let args: Vec<_> = args.iter().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(&args[..2], ["exec", "resume"]);
    assert_eq!(&args[args.len() - 3..], ["--", "native-thread", "-"]);
    assert!(!args.contains(&"--ignore-user-config"));
    assert!(args.contains(&"sandbox_workspace_write.network_access=false"));
    assert!(args.contains(&"sandbox_workspace_write.writable_roots=[\"worktree\",\"staging\"]"));
    let id = Uuid::nil();
    for resume in [false, true] {
        let args = claude_args(Path::new("mock-config.json"), id, resume, None);
        assert!(args
            .iter()
            .any(|s| s == if resume { "--resume" } else { "--session-id" }));
        assert!(args.iter().any(|s| s == "--strict-mcp-config"));
        assert!(args
            .windows(2)
            .any(|p| p[0] == "--setting-sources" && p[1].is_empty()));
        assert!(!args
            .iter()
            .any(|s| s == "--bare" || s == "--tools" || s == "--dangerously-skip-permissions"));
        assert!(args
            .windows(2)
            .any(|p| p[0] == "--permission-mode" && p[1] == "bypassPermissions"));
    }
}

#[test]
fn unverified_claude_launch_fails_before_any_config_write_or_cli_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = WorkerContext {
        executable: Path::new("fake-unavailable-worker"),
        state_dir: dir.path(),
        worktree: dir.path(),
        staging: dir.path(),
        primary_repo: dir.path(),
        final_mirror: dir.path(),
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 1,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    assert!(matches!(
        claude_worker(&ctx, Uuid::nil(), None),
        Err(Error::IsolationUnavailable(Vendor::Claude))
    ));
    assert!(dir.path().read_dir().unwrap().next().is_none());
}

#[test]
fn stream_events_use_the_same_contract() {
    let started = AgentEvent::Session {
        id: "fixture-thread".into(),
    };
    let message = AgentEvent::TextDelta {
        text: "hello".into(),
    };
    let thought = AgentEvent::ReasoningDelta {
        text: "thinking".into(),
    };
    assert_eq!(
        parse_codex(r#"{"type":"thread.started","thread_id":"fixture-thread"}"#),
        Some(started.clone())
    );
    assert_eq!(
        parse_claude(r#"{"type":"system","subtype":"init","session_id":"fixture-thread"}"#),
        Some(started)
    );
    assert_eq!(
        parse_codex(r#"{"type":"item.completed","item":{"type":"agent_message","text":"hello"}}"#),
        Some(message.clone())
    );
    assert_eq!(
        parse_claude(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hello"}}}"#
        ),
        Some(message)
    );
    assert_eq!(
        parse_claude(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"thinking"}}}"#
        ),
        Some(thought)
    );
    assert_eq!(
        parse_codex(r#"{"type":"turn.failed"}"#),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(
        parse_claude(r#"{"type":"result","is_error":false}"#),
        Some(AgentEvent::Finished { success: true })
    );
    assert_eq!(
        parse_claude(r#"{"type":"result","subtype":"success","result":"done"}"#),
        Some(AgentEvent::Finished { success: true })
    );
    assert_eq!(
        parse_claude(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"non-stream"}]}}"#
        ),
        Some(AgentEvent::TextDelta {
            text: "non-stream".into(),
        })
    );
    assert_eq!(parse_claude("bad json"), None);
}

#[test]
fn worker_write_roots_cannot_overlap_host_paths() {
    polyclave_adapters::set_claude_keychain_disabled(true);
    let tmp = tempfile::tempdir().unwrap();
    let stage = tmp.path().join("staging");
    let mirror = stage.join("mirror");
    let work = tmp.path().join("work");
    let primary = tmp.path().join("primary");
    for path in [&stage, &mirror, &work, &primary] {
        std::fs::create_dir(path).unwrap();
    }
    let ctx = WorkerContext {
        executable: Path::new("offline-only"),
        state_dir: tmp.path(),
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 1,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    assert!(matches!(codex_worker(&ctx), Err(Error::Invalid)));
}

struct MockWorkerIsolation;
impl WorkerIsolation for MockWorkerIsolation {
    fn verified_command(
        &self,
        worker: &Path,
        args: &[OsString],
        _roots: &[PathBuf],
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        Ok((worker.to_path_buf(), args.to_vec()))
    }
}

#[test]
fn prepare_isolated_home_links_only_credentials_and_skills() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let src_codex = dir.path().join("user-codex");
    let src_claude = dir.path().join("user-claude");
    for d in [
        &state,
        &src_codex,
        &src_codex.join("skills"),
        &src_claude,
        &src_claude.join("skills"),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(src_codex.join("auth.json"), "{}").unwrap();
    std::fs::write(src_codex.join("config.toml"), "ignored").unwrap();
    std::fs::write(src_claude.join(".credentials.json"), "{}").unwrap();
    std::fs::write(src_claude.join("settings.json"), "ignored").unwrap();

    let codex_iso = prepare_isolated_home_from(&state, Vendor::Codex, Some(&src_codex)).unwrap();
    assert!(codex_iso.join("auth.json").exists());
    assert!(codex_iso.join("skills").is_dir());
    assert!(!codex_iso.join("config.toml").exists());

    // Self-referential source_dir must be a safe no-op
    prepare_isolated_home_from(&state, Vendor::Codex, Some(&codex_iso)).unwrap();
    assert!(codex_iso.join("skills").is_dir());

    // Idempotent re-run when auth.json is removed from source
    std::fs::remove_file(src_codex.join("auth.json")).unwrap();
    prepare_isolated_home_from(&state, Vendor::Codex, Some(&src_codex)).unwrap();
    assert!(codex_iso.join("skills").is_dir());

    let claude_iso = prepare_isolated_home_from(&state, Vendor::Claude, Some(&src_claude)).unwrap();
    assert!(claude_iso.join(".credentials.json").exists());
    assert!(claude_iso.join("skills").is_dir());
    assert!(!claude_iso
        .join("skills")
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(!claude_iso.join("settings.json").exists());

    // Removing a skill from source removes its isolated link while preserving host-managed skills.
    let src_skill = src_claude.join("skills").join("from-user");
    let host_skill = claude_iso.join("skills").join("host-managed");
    std::fs::create_dir_all(&src_skill).unwrap();
    std::fs::create_dir_all(&host_skill).unwrap();
    prepare_isolated_home_from(&state, Vendor::Claude, Some(&src_claude)).unwrap();
    assert!(claude_iso.join("skills").join("from-user").exists());
    std::fs::remove_dir_all(&src_skill).unwrap();
    prepare_isolated_home_from(&state, Vendor::Claude, Some(&src_claude)).unwrap();
    assert!(claude_iso
        .join("skills")
        .join("from-user")
        .symlink_metadata()
        .is_err());
    assert!(host_skill.is_dir());
}

#[test]
fn claude_worker_uses_private_temp_for_claude_code() {
    polyclave_adapters::set_claude_keychain_disabled(true);
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for path in [&state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(path).unwrap();
    }
    let executable = dir
        .path()
        .join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 23,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let worker = claude_worker(&ctx, Uuid::nil(), Some(&MockWorkerIsolation)).unwrap();
    let values: Vec<_> = worker
        .env
        .iter()
        .filter(|(key, _)| key == "CLAUDE_CODE_TMPDIR")
        .collect();
    assert_eq!(values.len(), 1);
    let tmp = worker.env.iter().find(|(key, _)| key == "TMPDIR").unwrap();
    assert_eq!(values[0].1, tmp.1);
    assert!(Path::new(&values[0].1).starts_with(polyclave_os::canonical_real_path(&stage).unwrap()));
}

#[test]
fn claude_worker_sets_secure_storage_dir_when_isolated() {
    polyclave_adapters::set_claude_keychain_disabled(true);
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    let fake_cli = dir.path().join(if cfg!(windows) {
        "fake-claude.cmd"
    } else {
        "fake-claude"
    });
    for d in [&state, &state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 7,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let cmd = claude_worker(&ctx, Uuid::nil(), Some(&MockWorkerIsolation)).unwrap();
    assert!(cmd.env.iter().any(|(k, _)| k == "CLAUDE_CONFIG_DIR"));
    assert!(cmd
        .env
        .iter()
        .any(|(k, _)| k == "CLAUDE_SECURESTORAGE_CONFIG_DIR"));
    if std::env::var_os("USER").is_some() {
        assert!(cmd.env.iter().any(|(k, _)| k == "USER"));
    }
    assert!(state.join("tmp/mcp-turn-7.json").is_file());
}

#[test]
fn agy_and_dsh_args_match_expected_flags() {
    let paths: Vec<_> = ["worktree", "staging"]
        .into_iter()
        .map(PathBuf::from)
        .collect();

    let dsh = dsh_args(&paths, Some("dsh-session-9"));
    let dsh_strs: Vec<_> = dsh.iter().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(
        &dsh_strs[..7],
        [
            "--profile",
            "headless",
            "--json",
            "--permission-mode",
            "workspace-write",
            "--approval-policy",
            "never"
        ]
    );
    assert!(dsh_strs.windows(2).any(|w| w == ["--add-dir", "worktree"]));
    assert!(dsh_strs.windows(2).any(|w| w == ["--add-dir", "staging"]));
    assert!(dsh_strs
        .windows(2)
        .any(|w| w == ["--session-id", "dsh-session-9"]));
    assert!(!dsh_strs.contains(&"--model"));
    assert_real_dsh_headless_flags(&dsh_strs);
    assert_eq!(dsh_strs.last().copied(), Some("-"));
}

#[test]
fn agy_and_dsh_worker_reject_overlapping_write_roots_and_prepare_env() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    let overlap_mirror = stage.join("mirror");
    let fake_cli = dir.path().join(if cfg!(windows) {
        "fake-cli.cmd"
    } else {
        "fake-cli"
    });
    for d in [
        &state,
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &overlap_mirror,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let overlap_ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &overlap_mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 10,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    assert!(matches!(
        agy_acp_worker(
            &overlap_ctx,
            Path::new("polyclaved"),
            Some(&MockWorkerIsolation)
        ),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        dsh_worker(&overlap_ctx, Some(&MockWorkerIsolation)),
        Err(Error::Invalid)
    ));

    let valid_ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 11,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let agy_cmd = agy_acp_worker(
        &valid_ctx,
        Path::new("polyclaved"),
        Some(&MockWorkerIsolation),
    )
    .unwrap();
    assert!(!state.join("tmp/mcp-turn-11.json").exists());
    assert!(!state.join("isolated-homes/agy/mcp_config.json").exists());
    assert!(agy_cmd
        .env
        .iter()
        .any(|(k, v)| k == "POLYCLAVE_MCP_TOKEN" && v == "fixture-turn-key"));
    assert!(agy_cmd
        .env
        .iter()
        .any(|(k, v)| k == "GEMINI_HOME" && Path::new(v).ends_with("isolated-homes/agy")));

    let dsh_cmd = dsh_worker(&valid_ctx, Some(&MockWorkerIsolation)).unwrap();
    // `dsh` carries the token in the overlay's Authorization header instead.
    assert!(!dsh_cmd.env.iter().any(|(k, _)| k == "POLYCLAVE_MCP_TOKEN"));
    assert!(dsh_cmd
        .env
        .iter()
        .any(|(k, v)| k == "DSH_HOME" && Path::new(v).ends_with("isolated-homes/dsh")));
}

#[test]
fn agy_and_dsh_ndjson_parsers_emit_agent_events() {
    assert_eq!(
        parse_agy(r#"{"type":"init","session_id":"agy-1"}"#),
        Some(AgentEvent::Session { id: "agy-1".into() })
    );
    assert_eq!(
        parse_agy(r#"{"type":"message","role":"assistant","content":"hello agy"}"#),
        Some(AgentEvent::TextDelta {
            text: "hello agy".into()
        })
    );
    assert_eq!(
        parse_agy(r#"{"type":"message","role":"thought","content":"agy thinking"}"#),
        Some(AgentEvent::ReasoningDelta {
            text: "agy thinking".into()
        })
    );
    assert_eq!(
        parse_agy(r#"{"type":"result","status":"success"}"#),
        Some(AgentEvent::Finished { success: true })
    );
    assert_eq!(
        parse_agy(r#"{"type":"result","is_error":true}"#),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(parse_agy("not-json"), None);

    assert_eq!(
        parse_dsh(r#"{"type":"session.started","session_id":"dsh-1"}"#),
        Some(AgentEvent::Session { id: "dsh-1".into() })
    );
    assert_eq!(
        parse_dsh(
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"hello dsh"}}"#
        ),
        Some(AgentEvent::TextDelta {
            text: "hello dsh".into()
        })
    );
    assert_eq!(
        parse_dsh(r#"{"type":"item.completed","item":{"type":"reasoning","text":"dsh thinking"}}"#),
        Some(AgentEvent::ReasoningDelta {
            text: "dsh thinking".into()
        })
    );
    assert_eq!(
        parse_dsh(r#"{"type":"turn.completed"}"#),
        Some(AgentEvent::Finished { success: true })
    );
    assert_eq!(
        parse_dsh(r#"{"type":"run.failed"}"#),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(parse_dsh("not-json"), None);
}

#[test]
fn prepare_isolated_home_links_only_credentials_and_skills_for_agy_and_dsh() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let src_agy = dir.path().join("user-agy");
    let src_dsh = dir.path().join("user-dsh");
    for d in [
        &state,
        &src_agy,
        &src_agy.join("skills"),
        &src_dsh,
        &src_dsh.join("skills"),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(src_agy.join("oauth_creds.json"), "{}").unwrap();
    std::fs::write(src_agy.join("settings.json"), "ignored").unwrap();
    std::fs::write(
        src_dsh.join(".credentials.yaml"),
        "refs: DEEPSEEK_API_KEY\n",
    )
    .unwrap();
    std::fs::write(src_dsh.join("credentials.json"), "{}").unwrap();
    std::fs::write(src_dsh.join("config.toml"), "ignored").unwrap();

    let agy_iso = prepare_isolated_home_from(&state, Vendor::Agy, Some(&src_agy)).unwrap();
    assert!(agy_iso.join("oauth_creds.json").exists());
    assert!(agy_iso.join("skills").is_dir());
    assert!(!agy_iso.join("settings.json").exists());

    let dsh_iso = prepare_isolated_home_from(&state, Vendor::Dsh, Some(&src_dsh)).unwrap();
    assert!(dsh_iso.join(".credentials.yaml").exists());
    // Unix links the login file; Windows copies it as a private file.
    #[cfg(unix)]
    assert!(std::fs::symlink_metadata(dsh_iso.join(".credentials.yaml"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(dsh_iso.join("credentials.json").exists());
    assert!(!dsh_iso.join("auth.json").exists());
    assert!(dsh_iso.join("skills").is_dir());
    assert!(!dsh_iso.join("config.toml").exists());
}

#[test]
fn agy_login_token_links_into_worker_and_hub_homes_refreshes_and_clears_when_absent() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let login = "antigravity-cli/antigravity-oauth-token";
    let src_a = dir.path().join("user-agy-a");
    let src_b = dir.path().join("user-agy-b");
    let src_without_login = dir.path().join("user-agy-without-login");
    for src in [&src_a, &src_b] {
        std::fs::create_dir_all(src.join("antigravity-cli")).unwrap();
    }
    std::fs::create_dir_all(&src_without_login).unwrap();
    // Dummy login content only: no real credential value is read or written.
    std::fs::write(src_a.join(login), "fixture-login-a").unwrap();
    std::fs::write(src_b.join(login), "fixture-login-b").unwrap();

    for (bucket, to_hub) in [("isolated-homes", false), ("hub-homes", true)] {
        let prepare = |state: &Path, src: &Path| {
            if to_hub {
                prepare_hub_home_from(state, Vendor::Agy, Some(src))
            } else {
                prepare_isolated_home_from(state, Vendor::Agy, Some(src))
            }
        };
        let home = prepare(&state, &src_a).unwrap();
        assert!(home.ends_with(format!("{bucket}/agy")), "{home:?}");
        let dst = home.join(login);
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "fixture-login-a");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let parent = dst.parent().unwrap();
            let mode = std::fs::metadata(parent).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{bucket} must create a private parent dir");
            assert!(std::fs::symlink_metadata(&dst)
                .unwrap()
                .file_type()
                .is_symlink());
            assert_eq!(
                std::fs::read_link(&dst).unwrap(),
                polyclave_os::canonical_real_path(&src_a.join(login)).unwrap()
            );
        }

        // A login written to a new source location refreshes the link in place.
        let home_again = prepare(&state, &src_b).unwrap();
        assert_eq!(home_again, home);
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "fixture-login-b");

        // A source without the login file leaves no stale link behind. Unix
        // only: Windows copies credential files instead of linking them, and a
        // copy is kept when the source goes away, as for every other
        // credential entry.
        prepare(&state, &src_without_login).unwrap();
        #[cfg(unix)]
        {
            assert!(
                !dst.exists(),
                "{dst:?} must not resolve after the source went away"
            );
            assert!(std::fs::symlink_metadata(&dst).is_err(), "{dst:?}");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_seatbelt_isolation_allows_worktree_writes_and_blocks_outside_writes() {
    use polyclave_adapters::{MacosSeatbeltIsolation, WorkerIsolation};
    use std::ffi::OsString;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let staging = root.join("staging");
    let outside = root.join("outside");
    for d in [&state, &worktree, &staging, &outside] {
        std::fs::create_dir_all(d).unwrap();
    }

    let iso = MacosSeatbeltIsolation::detect(&state).expect("sandbox-exec on macOS");
    let bad_path = root.join("bad\"quote");
    assert!(iso.build_profile(&[bad_path]).is_err());

    let allowed_target = worktree.join("ok.txt");
    let (exe, args) = iso
        .verified_command(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from(format!("echo ok > {}", allowed_target.display())),
            ],
            &[worktree.clone(), staging.clone()],
        )
        .unwrap();
    let status = std::process::Command::new(&exe)
        .args(&args)
        .status()
        .unwrap();
    assert!(status.success(), "allowed write inside worktree failed");
    assert!(allowed_target.is_file());

    let blocked_target = outside.join("bad.txt");
    let (exe, args) = iso
        .verified_command(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from(format!("echo bad > {}", blocked_target.display())),
            ],
            &[worktree, staging],
        )
        .unwrap();
    let status = std::process::Command::new(&exe)
        .args(&args)
        .status()
        .unwrap();
    assert!(!status.success(), "write outside worktree must be denied");
    assert!(!blocked_target.exists());
}

/// Options of the real `dsh --profile headless`, taken from `dsh --help` and
/// `dsh --profile headless --help` (launcher flags `--profile <name>`,
/// `--patch <path>`; app flags `--json`, `--session-id <id>`,
/// `--permission-mode <preset>`, `--approval-policy <ask|never>`,
/// `--add-dir <path>`, `-h`). Launcher options must precede app flags.
const REAL_DSH_HEADLESS_OPTIONS: &[(&str, bool, bool)] = &[
    ("--profile", true, true),
    ("--patch", true, true),
    ("--json", false, false),
    ("--session-id", true, false),
    ("--permission-mode", true, false),
    ("--approval-policy", true, false),
    ("--add-dir", true, false),
    ("-h", false, false),
    ("--help", false, false),
];

fn assert_real_dsh_headless_flags(args: &[&str]) {
    let mut app_started = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if *arg == "-" || !arg.starts_with('-') {
            app_started = true;
            continue;
        }
        let (_, takes_value, is_launcher) = *REAL_DSH_HEADLESS_OPTIONS
            .iter()
            .find(|(name, _, _)| name == arg)
            .unwrap_or_else(|| panic!("real dsh headless rejects unknown option {arg}"));
        if is_launcher {
            assert!(
                !app_started,
                "real dsh requires launcher option {arg} before headless app flags: {args:?}"
            );
        } else {
            app_started = true;
        }
        if takes_value {
            assert!(it.next().is_some(), "{arg} needs a value");
        }
    }
}

/// A fake `dsh` that accepts only the options the real `dsh --profile headless`
/// accepts in their valid launcher-before-app order, checks `--patch` files
/// exist, and exits non-zero on anything else.
#[cfg(unix)]
const STRICT_FAKE_DSH: &str = r#"#!/bin/sh
profile=""
app_started=0
while [ $# -gt 0 ]; do
  case "$1" in
    --profile)
      [ $# -ge 2 ] || { echo "error: option '$1' argument missing" >&2; exit 1; }
      [ "$app_started" -eq 0 ] || { echo "error: launcher option '$1' must precede app flags" >&2; exit 1; }
      profile="$2"
      shift 2 ;;
    --patch)
      [ $# -ge 2 ] || { echo "error: option '$1' argument missing" >&2; exit 1; }
      [ "$app_started" -eq 0 ] || { echo "error: launcher option '$1' must precede app flags" >&2; exit 1; }
      [ -f "$2" ] || { echo "error: patch file '$2' missing" >&2; exit 1; }
      shift 2 ;;
    --session-id|--permission-mode|--add-dir)
      [ $# -ge 2 ] || { echo "error: option '$1' argument missing" >&2; exit 1; }
      app_started=1
      shift 2 ;;
    --approval-policy)
      [ $# -ge 2 ] || { echo "error: option '$1' argument missing" >&2; exit 1; }
      case "$2" in ask|never) ;; *) echo "error: option '--approval-policy' argument '$2' is invalid" >&2; exit 1 ;; esac
      app_started=1
      shift 2 ;;
    --json|-) app_started=1; shift ;;
    -*) echo "error: unknown option '$1'" >&2; exit 1 ;;
    *) app_started=1; shift ;;
  esac
done
[ "$profile" = "headless" ] || { echo "error: --profile headless is required" >&2; exit 1; }
echo '{"type":"final","sessionId":"dsh-strict-1","reason":{"kind":"completed"},"text":"ok"}'
"#;

#[cfg(unix)]
fn run_strict_fake_dsh(dir: &Path, args: &[OsString]) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt;
    let fake = dir.join("strict-fake-dsh");
    if !fake.exists() {
        std::fs::write(&fake, STRICT_FAKE_DSH).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::process::Command::new(&fake)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn dsh_worker_with_a_model_set_does_not_pass_model_and_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for d in [&state, &state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake_cli = dir.path().join(if cfg!(windows) {
        "fake-cli.cmd"
    } else {
        "fake-cli"
    });
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ctx = |model| WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 12,
        token: "fixture-turn-key",
        model,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: Some("dsh-session-9"),
    };

    let with_model = dsh_worker(&ctx(Some("deepseek-v4")), Some(&MockWorkerIsolation)).unwrap();
    let model_strs: Vec<_> = with_model
        .args
        .iter()
        .map(|s| s.to_str().unwrap())
        .collect();
    assert!(!model_strs.contains(&"--model"));
    assert!(!model_strs.iter().any(|a| a.contains("fixture-turn-key")));
    assert_eq!(&model_strs[..3], ["--profile", "headless", "--patch"]);
    let json_idx = model_strs.iter().position(|a| *a == "--json").unwrap();
    assert_eq!(
        &model_strs[json_idx - 2..json_idx],
        ["--patch", tmp_dsh_patch_path(&state, 12).to_str().unwrap()]
    );
    assert!(with_model
        .env
        .iter()
        .any(|(k, v)| k == "DSH_PERMISSION_MODE" && v == "workspace-write"));
    // dsh authenticates through the overlay header, so the token stays out of
    // the environment that dsh's own tools run with.
    assert!(!with_model
        .env
        .iter()
        .any(|(k, _)| k == "POLYCLAVE_MCP_TOKEN"));
    assert_real_dsh_headless_flags(&model_strs);

    let patch_path = tmp_dsh_patch_path(&state, 12);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&patch_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let patch_body = std::fs::read_to_string(&patch_path).unwrap();
    assert!(patch_body.contains("- id: agent-default-model"));
    assert!(patch_body.contains("provider: deepseek-official"));
    assert!(patch_body.contains("model: \"deepseek-v4\""));
    assert!(patch_body.contains("- insert:\n    - id: mcp-polyclave"));
    assert!(patch_body.contains("name: '@deepseek-ai/dsh-mcp-client'"));
    assert!(patch_body.contains("transport: streamable-http"));
    assert!(patch_body.contains("serverName: polyclave"));
    assert!(patch_body.contains("url: \"http://127.0.0.1:4310/mcp\""));
    assert!(patch_body.contains("Authorization: \"Bearer fixture-turn-key\""));
    assert!(patch_body.contains("startupTimeoutMs: 5000"));
    assert!(patch_body.contains("failOnStartupError: true"));

    #[cfg(unix)]
    {
        let ok = run_strict_fake_dsh(dir.path(), &with_model.args);
        assert!(
            ok.status.success(),
            "strict fake dsh rejected the worker args: {}",
            String::from_utf8_lossy(&ok.stderr)
        );
        // The strict fake must have teeth: the old `--model` argument fails.
        let mut invented_model = with_model.args.clone();
        invented_model.insert(invented_model.len() - 1, "--model".into());
        invented_model.insert(invented_model.len() - 1, "deepseek-v4".into());
        let rejected = run_strict_fake_dsh(dir.path(), &invented_model);
        assert!(!rejected.status.success());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("unknown option '--model'"));

        // Passing `--patch` after headless app flags must also fail.
        let bad_order = dsh_args(&[work.clone(), stage.clone()], Some("dsh-session-9"))
            .into_iter()
            .chain(["--patch".into(), patch_path.as_os_str().to_owned()])
            .collect::<Vec<_>>();
        let rejected_order = run_strict_fake_dsh(dir.path(), &bad_order);
        assert!(!rejected_order.status.success());
    }

    std::fs::remove_file(&patch_path).unwrap();
    let cmd = dsh_worker(&ctx(None), Some(&MockWorkerIsolation)).unwrap();
    let strs: Vec<_> = cmd.args.iter().map(|s| s.to_str().unwrap()).collect();
    assert!(!strs.contains(&"--model"));
    assert_real_dsh_headless_flags(&strs);
    let mcp_only_body = std::fs::read_to_string(&patch_path).unwrap();
    assert!(!mcp_only_body.contains("agent-default-model"));
    assert!(mcp_only_body.contains("- insert:\n    - id: mcp-polyclave"));
}
#[cfg(target_os = "macos")]
#[test]
fn claude_worker_seatbelt_isolates_host_state_and_cannot_reach_the_daemon() {
    polyclave_adapters::set_claude_keychain_disabled(true);
    use polyclave_adapters::MacosSeatbeltIsolation;
    use std::{ffi::OsStr, net::TcpListener, process::Command};

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = state.join("worktrees/current");
    let staging = state.join("staging/current.git");
    let other_attempt = state.join("worktrees/older");
    let mirror = state.join("mirror");
    let primary = root.join("primary");
    for path in [&worktree, &staging, &other_attempt, &mirror, &primary] {
        std::fs::create_dir_all(path).unwrap();
    }
    std::fs::create_dir_all(state.join("tmp")).unwrap();
    let auth = state.join("local-auth.token");
    let ledger = state.join("polyclave.sqlite-wal");
    let other_token = state.join("tmp/mcp-turn-10.json");
    let previous_attempt = other_attempt.join("old-result");
    for path in [&auth, &ledger, &other_token, &previous_attempt] {
        std::fs::write(path, b"public test sentinel").unwrap();
    }
    let mcp = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let main_api = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mcp_url = format!("http://{}/mcp", mcp.local_addr().unwrap());
    let ctx = WorkerContext {
        executable: Path::new("/bin/sh"),
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: &mcp_url,
        turn_id: 11,
        token: "fixture-turn",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let iso = MacosSeatbeltIsolation::detect(&state).unwrap();
    let worker = claude_worker(&ctx, Uuid::nil(), Some(&iso)).unwrap();
    let run = |program: &str, args: &[&OsStr]| {
        Command::new(&worker.executable)
            .args(&worker.args[..2])
            .arg(program)
            .args(args)
            .env_clear()
            .envs(worker.env.iter().cloned())
            .current_dir(&worker.cwd)
            .output()
            .unwrap()
    };
    let write = |path: &Path| {
        run(
            "/bin/sh",
            &[
                OsStr::new("-c"),
                OsStr::new("printf ok > \"$1\""),
                OsStr::new("fixture"),
                path.as_os_str(),
            ],
        )
        .status
        .success()
    };
    let connect = |listener: &TcpListener| {
        let port = listener.local_addr().unwrap().port().to_string();
        run(
            "/usr/bin/nc",
            &["-z", "-w", "1", "127.0.0.1", &port].map(OsStr::new),
        )
        .status
        .success()
    };
    let denied_reads = [&auth, &ledger, &other_token, &previous_attempt]
        .map(|path| !run("/bin/cat", &[path.as_os_str()]).status.success());
    let permitted_config = run(
        "/bin/cat",
        &[state.join("tmp/mcp-turn-11.json").as_os_str()],
    );
    assert!(write(&worktree.join("ok")));
    assert!(
        permitted_config.status.success(),
        "{:?}",
        permitted_config.stderr
    );
    assert!(connect(&mcp));
    assert_eq!(denied_reads, [true; 4]);
    assert!(!write(&state.join("forbidden")));
    assert!(!write(&mirror.join("forbidden")));
    assert!(!write(&primary.join("forbidden")));
    // Outbound loopback is limited to the MCP port and the Worker's dev window, so the
    // daemon's own port stays out of reach — and even if it were, the token is unreadable.
    assert!(!connect(&main_api));
    assert!(
        !run("/bin/cat", &[state.join("local-auth.token").as_os_str()],)
            .status
            .success()
    );
    let tmp = worker.env.iter().find(|(key, _)| key == "TMPDIR").unwrap();
    assert!(Path::new(&tmp.1).starts_with(&staging));
    assert!(write(&Path::new(&tmp.1).join("ok")));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_seatbelt_allows_mdns_resolution_and_denies_sensitive_home_paths() {
    use polyclave_adapters::{MacosSeatbeltIsolation, WorkerIsolation};
    use std::{ffi::OsStr, process::Command};

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = state.join("worktrees/current");
    let staging = state.join("staging/current.git");
    let fake_home = root.join("fake-home");
    for path in [&worktree, &staging, &fake_home] {
        std::fs::create_dir_all(path).unwrap();
    }
    let sensitive_files = [
        fake_home.join(".ssh/id_test"),
        fake_home.join(".codex/auth.json"),
        fake_home.join(".config/gh/hosts.yml"),
        fake_home.join(".aws/credentials"),
        fake_home.join(".gnupg/secring.gpg"),
        fake_home.join(".kube/config"),
        fake_home.join(".netrc"),
        fake_home.join(".git-credentials"),
    ];
    for file in &sensitive_files {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"secret-fixture").unwrap();
    }

    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(fake_home);
    let (exe, args) = iso
        .verified_worker_command(
            Path::new("/usr/bin/dscacheutil"),
            &[],
            &[worktree.clone(), staging.clone()],
            &state.join("tmp/mcp-turn-1.json"),
            "http://127.0.0.1:4310/mcp",
        )
        .unwrap();

    let dns = Command::new(&exe)
        .args(&args[..2])
        .args([
            "/usr/bin/dscacheutil",
            "-q",
            "host",
            "-a",
            "name",
            "localhost",
        ])
        .output()
        .unwrap();
    assert!(
        dns.status.success(),
        "DNS lookup inside Seatbelt failed: {}",
        String::from_utf8_lossy(&dns.stderr)
    );
    let dns_stdout = String::from_utf8_lossy(&dns.stdout);
    assert!(
        dns_stdout.contains("127.0.0.1") || dns_stdout.contains("::1"),
        "unexpected dscacheutil output: {dns_stdout}"
    );

    for file in &sensitive_files {
        let out = Command::new(&exe)
            .args(&args[..2])
            .arg("/bin/cat")
            .arg(file.as_os_str())
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "Seatbelt allowed reading sensitive path {}",
            file.display()
        );
    }
    let _ = OsStr::new("");
}

#[test]
fn seatbelt_profile_includes_mdns_and_proxy_and_auth_helpers_compile() {
    polyclave_adapters::set_claude_keychain_disabled(true);
    let _ = polyclave_adapters::base_environment();
    let _ = polyclave_adapters::claude_auth_environment();
    #[cfg(target_os = "macos")]
    {
        let dir = tempfile::tempdir().unwrap();
        let state = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let fake_home = state.join("home");
        std::fs::create_dir_all(&fake_home).unwrap();
        let iso = polyclave_adapters::MacosSeatbeltIsolation::detect(&state)
            .unwrap()
            .with_home_dir(fake_home);
        let profile = iso.build_profile(&[state.join("work")]).unwrap();
        assert!(profile.contains("/private/var/run/mDNSResponder"));
        for rel in [
            ".ssh",
            ".codex",
            ".config/gh",
            ".aws",
            ".gnupg",
            ".kube",
            ".netrc",
            ".git-credentials",
        ] {
            assert!(profile.contains(rel), "profile missing {rel}");
        }

        let with_proxy = iso
            .with_proxy_urls(vec![
                "http://127.0.0.1:7890".into(),
                "socks5h://user:pass@localhost:1080".into(),
                "https://proxy.corp:8443".into(),
                "http://10.0.0.1:8080".into(),
                "http://bad\"quote:9999".into(),
            ])
            .build_profile(&[state.join("work")])
            .unwrap();
        assert!(with_proxy.contains("(remote tcp \"localhost:7890\")"));
        assert!(with_proxy.contains("(remote tcp \"localhost:1080\")"));
        assert!(with_proxy.contains(
            "(require-all (remote tcp \"*:8443\") (require-not (remote ip \"localhost:*\")))"
        ));
        assert!(with_proxy.contains(
            "(require-all (remote tcp \"*:8080\") (require-not (remote ip \"localhost:*\")))"
        ));
        assert!(!with_proxy.contains("10.0.0.1"));
        assert!(!with_proxy.contains("9999"));
        assert!(!with_proxy.contains("(allow network-outbound (remote ip \"localhost:*\"))"));

        let out = std::process::Command::new("/usr/bin/sandbox-exec")
            .args(["-p", &with_proxy, "/usr/bin/true"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "sandbox-exec rejected proxy SBPL profile: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_profile_denies_gcloud_home_subpath() {
    let dir = tempfile::tempdir().unwrap();
    let state = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let home = state.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let profile = polyclave_adapters::MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(home.clone())
        .build_profile(&[state.join("work")])
        .unwrap();
    let denial = format!(
        "(subpath \"{}\")",
        home.join(".config").join("gcloud").display()
    );
    assert!(profile
        .lines()
        .any(|line| line.starts_with("(deny file-read*") && line.contains(&denial)));
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_profile_allows_signal_to_same_sandbox_not_self() {
    let dir = tempfile::tempdir().unwrap();
    let state = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let home = state.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let profile = polyclave_adapters::MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(home)
        .build_profile(&[state.join("work")])
        .unwrap();
    assert!(
        profile.contains("(allow signal (target same-sandbox))"),
        "expected same-sandbox signal rule in profile:\n{profile}"
    );
    assert!(
        !profile.contains("(allow signal (target self))"),
        "unexpected (allow signal (target self)) in profile:\n{profile}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn claude_worker_seatbelt_allows_turn_tmp_and_blocks_uid_and_sibling_tmp() {
    use polyclave_adapters::MacosSeatbeltIsolation;
    use std::{ffi::OsStr, os::unix::fs::MetadataExt, process::Command};

    polyclave_adapters::set_claude_keychain_disabled(true);
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = state.join("worktrees/current");
    let staging = state.join("staging/current.git");
    let mirror = state.join("mirror");
    let primary = root.join("primary");
    for path in [&worktree, &staging, &mirror, &primary, &state.join("tmp")] {
        std::fs::create_dir_all(path).unwrap();
    }
    let mcp = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mcp_url = format!("http://{}/mcp", mcp.local_addr().unwrap());
    let ctx = WorkerContext {
        executable: Path::new("/bin/sh"),
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: &mcp_url,
        turn_id: 19,
        token: "fixture-turn-19",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let iso = MacosSeatbeltIsolation::detect(&state).unwrap();
    let worker = claude_worker(&ctx, Uuid::nil(), Some(&iso)).unwrap();
    let uid = std::fs::metadata(&state).unwrap().uid();
    let allowed_tmp_dir = worker
        .env
        .iter()
        .find(|(k, _)| k == "CLAUDE_CODE_TMPDIR")
        .map(|(_, v)| PathBuf::from(v))
        .unwrap();
    assert_eq!(
        allowed_tmp_dir.parent().unwrap(),
        staging.join("polyclave-tmp")
    );
    let profile = worker.args[1].to_str().unwrap();
    assert!(profile.contains(&format!("(subpath \"{}\")", allowed_tmp_dir.display())));
    assert!(profile.contains(&format!(
        "(deny file-read* file-write* (subpath \"/private/tmp/claude-{uid}\"))"
    )));

    let probe_id = Uuid::new_v4();
    let allowed_file = allowed_tmp_dir.join(format!("polyclave-test-{probe_id}"));
    let denied_file = PathBuf::from(format!("/private/tmp/polyclave-denied-{probe_id}"));
    let _ = std::fs::remove_file(&allowed_file);
    let _ = std::fs::remove_file(&denied_file);

    let run_write = |target: &Path| {
        Command::new(&worker.executable)
            .args(&worker.args[..2])
            .arg("/bin/sh")
            .args([
                OsStr::new("-c"),
                OsStr::new("mkdir -p \"$(dirname \"$1\")\" && printf ok > \"$1\""),
                OsStr::new("fixture"),
                target.as_os_str(),
            ])
            .env_clear()
            .envs(worker.env.iter().cloned())
            .current_dir(&worker.cwd)
            .output()
            .unwrap()
    };

    let ok_out = run_write(&allowed_file);
    let _ = std::fs::remove_file(&allowed_file);
    assert!(
        ok_out.status.success(),
        "expected write under {} to succeed, stderr: {}",
        allowed_tmp_dir.display(),
        String::from_utf8_lossy(&ok_out.stderr)
    );

    let peer = staging
        .join("polyclave-tmp")
        .join(format!("peer-{probe_id}"));
    assert!(!run_write(&peer).status.success(), "sibling turn writable");

    let denied_out = run_write(&denied_file);
    let _ = std::fs::remove_file(&denied_file);
    assert!(
        !denied_out.status.success(),
        "expected sibling /private/tmp write to be blocked"
    );
}

#[test]
fn vendor_capabilities_matrix_covers_all_four_vendors() {
    let expected = [
        (
            Vendor::Codex,
            "codex",
            "codex_cli",
            true,
            McpInjection::CodexCliConfig,
            true,
            false,
        ),
        (
            Vendor::Claude,
            "claude",
            "claude_cli",
            true,
            McpInjection::ClaudeMcpConfigFile,
            true,
            true,
        ),
        (
            Vendor::Agy,
            "agy",
            "agy_cli",
            true,
            McpInjection::AcpBridge,
            false,
            true,
        ),
        (
            Vendor::Dsh,
            "dsh",
            "dsh_cli",
            true,
            McpInjection::DshPatchOverlay,
            true,
            true,
        ),
    ];
    assert_eq!(ALL_VENDORS.len(), expected.len());
    for (
        vendor,
        cli_name,
        hub_provider_kind,
        uses_host_staging,
        mcp_injection,
        supports_reasoning_effort,
        requires_external_isolation,
    ) in expected
    {
        assert!(ALL_VENDORS.contains(&vendor));
        let cap = vendor_capabilities(vendor);
        assert_eq!(cap.vendor, vendor);
        assert_eq!(cap.cli_name, cli_name);
        assert_eq!(cap.hub_provider_kind, hub_provider_kind);
        assert_eq!(cap.uses_host_staging, uses_host_staging);
        assert_eq!(cap.mcp_injection, mcp_injection);
        assert_eq!(cap.supports_reasoning_effort, supports_reasoning_effort);
        assert_eq!(cap.requires_external_isolation, requires_external_isolation);
    }
}

#[test]
fn dsh_worker_normalizes_blank_and_default_models_to_no_model_entry() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for d in [&state, &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake_cli = dir.path().join(if cfg!(windows) {
        "fake-cli.cmd"
    } else {
        "fake-cli"
    });
    std::fs::write(
        &fake_cli,
        if cfg!(windows) {
            "@echo off\r\nexit /b 0\r\n"
        } else {
            "#!/bin/sh\nexit 0\n"
        },
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ctx = |model| WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 7,
        token: "fixture-turn-key",
        model,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    for model in [
        Some(""),
        Some("   "),
        Some("default"),
        Some(" default "),
        None,
    ] {
        let command = dsh_worker(&ctx(model), Some(&MockWorkerIsolation)).unwrap();
        let patch = tmp_dsh_patch_path(&state, 7);
        assert!(
            command.args.iter().any(|a| a == "--patch"),
            "model {model:?} must still pass the overlay"
        );
        let body = std::fs::read_to_string(&patch)
            .unwrap_or_else(|e| panic!("model {model:?} should write the overlay: {e}"));
        assert!(
            body.contains("- id: credentials\n  disabled: false\n"),
            "model {model:?} must re-enable credentials: {body}"
        );
        assert!(
            !body.contains("agent-default-model"),
            "model {model:?} must not pin a model: {body}"
        );
        assert!(body.contains("- insert:\n    - id: mcp-polyclave"));
        std::fs::remove_file(&patch).unwrap();
    }

    // A real model is still pinned.
    dsh_worker(&ctx(Some("deepseek-v4")), Some(&MockWorkerIsolation)).unwrap();
    let patch = tmp_dsh_patch_path(&state, 7);
    let body = std::fs::read_to_string(&patch).unwrap();
    assert!(body.contains("model: \"deepseek-v4\""), "{body}");
    std::fs::remove_file(&patch).unwrap();
}

#[test]
fn dsh_patch_yaml_escapes_special_chars_and_rejects_control_chars() {
    let credentials_only = render_dsh_patch_yaml(None, None).unwrap();
    assert_eq!(credentials_only, "- id: credentials\n  disabled: false\n");
    assert!(matches!(
        render_dsh_patch_yaml(None, Some("   ")),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        render_dsh_patch_yaml(None, Some("bad\nmodel")),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        render_dsh_patch_yaml(Some(("http://127.0.0.1:4310/mcp", "tok\r\n")), None),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        render_dsh_patch_yaml(Some(("", "tok")), None),
        Err(Error::Invalid)
    ));

    let model_only = render_dsh_patch_yaml(None, Some("deepseek-\"v4\": pro")).unwrap();
    assert!(model_only.contains("- id: credentials\n  disabled: false\n"));
    assert!(model_only.contains("provider: deepseek-official"));
    assert!(model_only.contains(r#"model: "deepseek-\"v4\": pro""#));
    assert!(!model_only.contains("mcp-polyclave"));

    let mcp_only =
        render_dsh_patch_yaml(Some(("http://127.0.0.1:9999/mcp", "tok-\"1")), None).unwrap();
    assert!(mcp_only.contains("- id: credentials\n  disabled: false\n"));
    assert!(!mcp_only.contains("agent-default-model"));
    assert!(mcp_only.contains("- insert:\n    - id: mcp-polyclave"));
    assert!(mcp_only.contains(r#"Authorization: "Bearer tok-\"1""#));

    let patched_args = dsh_args_with_patch(
        Some(Path::new("/tmp/overlay.yml")),
        &[PathBuf::from("wt")],
        None,
    );
    let patched_strs: Vec<_> = patched_args.iter().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(
        &patched_strs[..4],
        ["--profile", "headless", "--patch", "/tmp/overlay.yml"]
    );
    assert_real_dsh_headless_flags(&patched_strs);
}

struct DshFixture {
    _dir: tempfile::TempDir,
    state: PathBuf,
    work: PathBuf,
    stage: PathBuf,
    primary: PathBuf,
    mirror: PathBuf,
    fake_cli: PathBuf,
}

impl DshFixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let work = dir.path().join("work");
        let stage = dir.path().join("stage");
        let primary = dir.path().join("primary");
        let mirror = dir.path().join("mirror");
        for path in [&state, &work, &stage, &primary, &mirror] {
            std::fs::create_dir_all(path).unwrap();
        }
        let fake_cli = dir.path().join(if cfg!(windows) {
            "fake-dsh.cmd"
        } else {
            "fake-dsh"
        });
        std::fs::write(
            &fake_cli,
            if cfg!(windows) {
                "@echo off\r\nexit /b 0\r\n"
            } else {
                "#!/bin/sh\nexit 0\n"
            },
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self {
            _dir: dir,
            state,
            work,
            stage,
            primary,
            mirror,
            fake_cli,
        }
    }

    fn ctx<'a>(
        &'a self,
        model: Option<&'a str>,
        reasoning_effort: Option<ReasoningEffort>,
        turn_id: i64,
    ) -> WorkerContext<'a> {
        WorkerContext {
            executable: &self.fake_cli,
            state_dir: &self.state,
            worktree: &self.work,
            staging: &self.stage,
            primary_repo: &self.primary,
            final_mirror: &self.mirror,
            mcp_url: "http://127.0.0.1:4310/mcp",
            turn_id,
            token: "fixture-turn-key",
            model,
            reasoning_effort,
            codex_service_tier: None,
            thread: None,
        }
    }
}

#[test]
fn dsh_deepseek_flash_renders_supported_reasoning_efforts_and_defaults_to_unset() {
    let f = DshFixture::new();
    for (turn_id, effort, expected) in [
        (70, ReasoningEffort::Max, Some("max")),
        (71, ReasoningEffort::High, Some("high")),
        (72, ReasoningEffort::Low, Some("low")),
        (73, ReasoningEffort::High, None),
    ] {
        let ctx = f.ctx(
            Some("deepseek-official/deepseek-flash"),
            (turn_id != 73).then_some(effort),
            turn_id,
        );
        dsh_worker_from(&ctx, Some(&MockWorkerIsolation), None).unwrap();
        let body = std::fs::read_to_string(tmp_dsh_patch_path(&f.state, turn_id)).unwrap();
        assert!(body.contains("    provider: deepseek-official\n"), "{body}");
        assert!(body.contains("    model: \"deepseek-flash\"\n"), "{body}");
        match expected {
            Some(level) => assert!(
                body.contains(&format!("    reasoningEffort: {level}\n")),
                "{body}"
            ),
            None => assert!(!body.contains("reasoningEffort"), "{body}"),
        }
        std::fs::remove_file(tmp_dsh_patch_path(&f.state, turn_id)).unwrap();
    }

    let direct = render_dsh_patch_yaml_with_effort(
        None,
        Some("deepseek-official/deepseek-v4-pro"),
        Some(ReasoningEffort::Max),
    )
    .unwrap();
    assert!(direct.contains("    provider: deepseek-official\n"));
    assert!(direct.contains("    model: \"deepseek-v4-pro\"\n"));
    assert!(direct.contains("    reasoningEffort: max\n"), "{direct}");

    let account = render_dsh_patch_yaml_with_effort(
        None,
        Some("deepseek-account/deepseek-flash"),
        Some(ReasoningEffort::Max),
    )
    .unwrap();
    assert!(account.contains("    provider: deepseek-account\n"));
    assert!(account.contains("    reasoningEffort: max\n"), "{account}");

    let defaulted =
        render_dsh_patch_yaml_with_effort(None, None, Some(ReasoningEffort::Max)).unwrap();
    assert!(defaulted.contains("    provider: deepseek-official\n"));
    assert!(defaulted.contains("    model: \"deepseek-flash\"\n"));
    assert!(
        defaulted.contains("    reasoningEffort: max\n"),
        "{defaulted}"
    );
}

#[test]
fn dsh_rejects_unsupported_deepseek_efforts_without_writing_an_overlay() {
    let f = DshFixture::new();
    for (turn_id, effort, label) in [
        (80, ReasoningEffort::Medium, "medium"),
        (81, ReasoningEffort::Xhigh, "xhigh"),
    ] {
        let ctx = f.ctx(
            Some("deepseek-official/deepseek-flash"),
            Some(effort),
            turn_id,
        );
        let error = match dsh_worker_from(&ctx, Some(&MockWorkerIsolation), None) {
            Ok(_) => panic!("unsupported effort must be rejected"),
            Err(error) => error,
        };
        assert!(
            matches!(error, Error::UnsupportedReasoningEffort { .. }),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(
            message.contains("deepseek-official/deepseek-flash"),
            "{message}"
        );
        assert!(message.contains(label), "{message}");
        assert!(message.contains("off, low, high, max"), "{message}");
        assert!(message.contains("low, high, max"), "{message}");
        assert!(!tmp_dsh_patch_path(&f.state, turn_id).exists());
    }

    // Non-DeepSeek routes keep the cross-vendor values for their own adapters.
    let passthrough = render_dsh_patch_yaml_with_effort(
        None,
        Some("nvidia/z-ai/glm-5.3-flash"),
        Some(ReasoningEffort::Medium),
    )
    .unwrap();
    assert!(
        passthrough.contains("    reasoningEffort: medium\n"),
        "{passthrough}"
    );

    let account = match render_dsh_patch_yaml_with_effort(
        None,
        Some("deepseek-account/deepseek-flash"),
        Some(ReasoningEffort::Xhigh),
    ) {
        Ok(_) => panic!("deepseek account route must reject xhigh"),
        Err(error) => error,
    };
    assert!(account
        .to_string()
        .contains("deepseek-account/deepseek-flash"));
}

#[test]
fn dsh_profile_overlay_preserves_user_model_config_and_unrelated_mcp_rows() {
    let f = DshFixture::new();
    let user_dsh = f._dir.path().join("user-dsh");
    let headless = user_dsh.join("profiles").join("headless");
    std::fs::create_dir_all(&headless).unwrap();
    let user_patch = headless.join("cordis.patch.yml");
    let original = "\
- id: llm-pi-ai
  config:
    providers:
      local-fixture:
        api: openai-completions
        baseURL: http://127.0.0.1:1/v1
- insert:
    - id: mcp-existing-user-service
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        transport: streamable-http
        serverName: existing-user-service
        url: http://127.0.0.1:2/mcp
- id: agent-default-model
  config:
    provider: deepseek-official
    model: deepseek-flash
    reasoningEffort: low
";
    std::fs::write(&user_patch, original).unwrap();

    // No explicit effort: restating the same requested model keeps the user's
    // existing reasoningEffort instead of resetting it to the vendor default.
    let ctx = f.ctx(Some("deepseek-official/deepseek-flash"), None, 90);
    let command = dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh)).unwrap();
    let overlay = tmp_dsh_patch_path(&f.state, 90);
    let body = std::fs::read_to_string(&overlay).unwrap();
    assert!(body.contains("    provider: deepseek-official\n"), "{body}");
    assert!(body.contains("    model: \"deepseek-flash\"\n"), "{body}");
    assert!(body.contains("    reasoningEffort: low\n"), "{body}");
    assert!(
        body.contains("- id: mcp-existing-user-service\n  disabled: true\n"),
        "{body}"
    );
    assert!(!body.contains("local-fixture"), "{body}");
    let args: Vec<_> = command
        .args
        .iter()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(
        &args[..6],
        [
            "--profile",
            "headless",
            "--patch",
            user_patch.to_str().unwrap(),
            "--patch",
            overlay.to_str().unwrap(),
        ]
    );
    assert_eq!(std::fs::read_to_string(&user_patch).unwrap(), original);
    assert!(!std::fs::read_to_string(&overlay)
        .unwrap()
        .contains("http://127.0.0.1:2/mcp"));

    // Explicit max replaces the user's low value in the later overlay.
    let ctx = f.ctx(
        Some("deepseek-official/deepseek-flash"),
        Some(ReasoningEffort::Max),
        91,
    );
    dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh)).unwrap();
    let body = std::fs::read_to_string(tmp_dsh_patch_path(&f.state, 91)).unwrap();
    assert!(body.contains("    reasoningEffort: max\n"), "{body}");
    assert!(!body.contains("reasoningEffort: low"), "{body}");

    // A different model on the same provider keeps the user's configured
    // effort; a different provider leaves its native default in force.
    let ctx = f.ctx(Some("deepseek-official/deepseek-v4-pro"), None, 92);
    dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh)).unwrap();
    let body = std::fs::read_to_string(tmp_dsh_patch_path(&f.state, 92)).unwrap();
    assert!(body.contains("    model: \"deepseek-v4-pro\"\n"), "{body}");
    assert!(body.contains("    reasoningEffort: low\n"), "{body}");

    let ctx = f.ctx(Some("nvidia/z-ai/glm-5.3-flash"), None, 94);
    dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh)).unwrap();
    let body = std::fs::read_to_string(tmp_dsh_patch_path(&f.state, 94)).unwrap();
    assert!(body.contains("    provider: nvidia\n"), "{body}");
    assert!(!body.contains("reasoningEffort"), "{body}");
    assert_eq!(std::fs::read_to_string(&user_patch).unwrap(), original);

    // An effort-only request keeps the provider/model selected by the user's
    // profile and applies the explicit level to that model.
    let ctx = f.ctx(None, Some(ReasoningEffort::Max), 93);
    dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh)).unwrap();
    let body = std::fs::read_to_string(tmp_dsh_patch_path(&f.state, 93)).unwrap();
    assert!(body.contains("    provider: deepseek-official\n"), "{body}");
    assert!(body.contains("    model: \"deepseek-flash\"\n"), "{body}");
    assert!(body.contains("    reasoningEffort: max\n"), "{body}");
    assert_eq!(std::fs::read_to_string(&user_patch).unwrap(), original);

    // The renderer also preserves an explicit native "off" while unspecified.
    let off_patch = f._dir.path().join("off-profile.yml");
    std::fs::write(
        &off_patch,
        "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: deepseek-flash\n    reasoningEffort: \"off\"\n",
    )
    .unwrap();
    let rendered = render_dsh_patch_yaml_for_profile(
        None,
        Some("deepseek-official/deepseek-flash"),
        None,
        Some(&off_patch),
    )
    .unwrap();
    assert!(
        rendered.contains("    reasoningEffort: off\n"),
        "{rendered}"
    );
}

#[test]
fn dsh_profile_reader_handles_quotes_comments_and_last_model_patch_wins() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("cordis.patch.yml");
    std::fs::write(
        &profile,
        "\
- id: agent-default-model
  config:
    provider: \"deepseek-official\" # quoted route
    model: 'deepseek-flash'
    reasoningEffort: low # earlier selection
- id: credentials
  disabled: false
- id: agent-default-model
  config: {provider: deepseek-official, model: deepseek-v4-pro, reasoningEffort: \"max\"}
",
    )
    .unwrap();
    let rendered = render_dsh_patch_yaml_for_profile(
        None,
        Some("deepseek-official/deepseek-v4-pro"),
        None,
        Some(&profile),
    )
    .unwrap();
    assert!(rendered.contains("    provider: deepseek-official\n"));
    assert!(rendered.contains("    model: \"deepseek-v4-pro\"\n"));
    assert!(
        rendered.contains("    reasoningEffort: max\n"),
        "{rendered}"
    );
}

#[test]
fn dsh_profile_unsupported_and_unresolved_effort_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    for (label, value) in [("medium", "medium"), ("xhigh", "xhigh")] {
        let profile = dir.path().join(format!("profile-{label}.yml"));
        std::fs::write(
            &profile,
            format!(
                "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: deepseek-flash\n    reasoningEffort: {value}\n"
            ),
        )
        .unwrap();
        let error = match render_dsh_patch_yaml_for_profile(
            None,
            Some("deepseek-official/deepseek-flash"),
            None,
            Some(&profile),
        ) {
            Ok(_) => panic!("stored unsupported effort {label} must fail closed"),
            Err(error) => error,
        };
        assert!(
            matches!(error, Error::UnsupportedReasoningEffort { .. }),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(message.contains(label), "{message}");
        assert!(message.contains("off, low, high, max"), "{message}");

        // An explicit, fully specified request intentionally replaces all
        // three schema fields instead of inheriting the legacy invalid value.
        let overridden = render_dsh_patch_yaml_for_profile(
            None,
            Some("deepseek-official/deepseek-flash"),
            Some(ReasoningEffort::Max),
            Some(&profile),
        )
        .unwrap();
        assert!(overridden.contains("    reasoningEffort: max\n"));
        assert!(!overridden.contains(label), "{overridden}");
    }

    let dynamic = dir.path().join("profile-dynamic.yml");
    std::fs::write(
        &dynamic,
        "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: deepseek-flash\n    reasoningEffort: !!js \"context.reasoning ?? 'high'\"\n",
    )
    .unwrap();
    for (model, effort) in [
        (Some("deepseek-official/deepseek-flash"), None),
        (None, Some(ReasoningEffort::Max)),
    ] {
        let error = match render_dsh_patch_yaml_for_profile(None, model, effort, Some(&dynamic)) {
            Ok(_) => panic!("unresolved user model config must fail closed"),
            Err(error) => error,
        };
        assert!(
            matches!(error, Error::DshModelConfigUnresolved),
            "{error:?}"
        );
    }
    // With both requested model and effort explicit, every field that DSH's
    // schema accepts is restated intentionally.
    let explicit = render_dsh_patch_yaml_for_profile(
        None,
        Some("deepseek-official/deepseek-flash"),
        Some(ReasoningEffort::Max),
        Some(&dynamic),
    )
    .unwrap();
    assert!(
        explicit.contains("    reasoningEffort: max\n"),
        "{explicit}"
    );

    let not_a_file = dir.path().join("profile-directory");
    std::fs::create_dir(&not_a_file).unwrap();
    let error = match render_dsh_patch_yaml_for_profile(
        None,
        Some("deepseek-official/deepseek-flash"),
        None,
        Some(&not_a_file),
    ) {
        Ok(_) => panic!("unreadable user profile must fail closed"),
        Err(error) => error,
    };
    assert!(matches!(error, Error::DshProfileUnreadable), "{error:?}");

    let spaced_dash = dir.path().join("profile-spaced-dash.yml");
    std::fs::write(
        &spaced_dash,
        "-   id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: deepseek-flash\n    reasoningEffort: low\n",
    )
    .unwrap();
    let error = match render_dsh_patch_yaml_for_profile(
        None,
        Some("deepseek-official/deepseek-flash"),
        None,
        Some(&spaced_dash),
    ) {
        Ok(_) => panic!("malformed YAML indentation must fail closed"),
        Err(error) => error,
    };
    assert!(matches!(error, Error::DshProfileUnparsable), "{error:?}");

    let flow = dir.path().join("profile-flow.yml");
    std::fs::write(
        &flow,
        "- {id: agent-default-model, config: {provider: deepseek-official, model: deepseek-flash, reasoningEffort: low}}\n",
    )
    .unwrap();
    let error = match render_dsh_patch_yaml_for_profile(
        None,
        Some("deepseek-official/deepseek-flash"),
        None,
        Some(&flow),
    ) {
        Ok(_) => panic!("unrecognized flow patch for the target row must fail closed"),
        Err(error) => error,
    };
    assert!(
        matches!(error, Error::DshModelConfigUnresolved),
        "{error:?}"
    );
}

#[test]
fn concurrent_dsh_worker_overlays_keep_distinct_efforts_and_clean_up() {
    use std::sync::{Arc, Barrier};

    let f = DshFixture::new();
    let barrier = Arc::new(Barrier::new(3));
    let cases = [
        (101, Some(ReasoningEffort::Max), Some("max")),
        (102, Some(ReasoningEffort::High), Some("high")),
        (103, None, None),
    ];
    let patches: Vec<PathBuf> = std::thread::scope(|scope| {
        let handles: Vec<_> = cases
            .into_iter()
            .map(|(turn_id, effort, _)| {
                let barrier = barrier.clone();
                let fixture = &f;
                scope.spawn(move || {
                    let ctx =
                        fixture.ctx(Some("deepseek-official/deepseek-flash"), effort, turn_id);
                    barrier.wait();
                    dsh_worker_from(&ctx, Some(&MockWorkerIsolation), None).unwrap();
                    tmp_dsh_patch_path(&fixture.state, turn_id)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for ((_, _, expected), path) in cases.into_iter().zip(&patches) {
        let body = std::fs::read_to_string(path).unwrap();
        match expected {
            Some(level) => assert!(
                body.contains(&format!("    reasoningEffort: {level}\n")),
                "{path:?}: {body}"
            ),
            None => assert!(!body.contains("reasoningEffort"), "{path:?}: {body}"),
        }
    }
    assert_ne!(patches[0], patches[1]);
    assert_ne!(patches[1], patches[2]);
    assert_ne!(patches[0], patches[2]);
    for path in patches {
        std::fs::remove_file(&path).unwrap();
        assert!(!path.exists());
    }
    let leftovers: Vec<_> = std::fs::read_dir(f.state.join("tmp"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().starts_with("dsh-patch-turn-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn parse_dsh_handles_real_headless_json_events() {
    assert_eq!(
        parse_dsh(r#"{"type":"session","sessionId":"sess-42"}"#),
        Some(AgentEvent::Session {
            id: "sess-42".into()
        })
    );
    assert_eq!(parse_dsh(r#"{"type":"session","sessionId":""}"#), None);
    assert_eq!(
        parse_dsh(r#"{"type":"status","status":"turn_start"}"#),
        None
    );
    assert_eq!(
        parse_dsh(r#"{"type":"thinking","text":"analyzing"}"#),
        Some(AgentEvent::ReasoningDelta {
            text: "analyzing".into()
        })
    );
    assert_eq!(parse_dsh(r#"{"type":"thinking","text":""}"#), None);
    assert_eq!(
        parse_dsh(r#"{"type":"text","text":"answer"}"#),
        Some(AgentEvent::TextDelta {
            text: "answer".into()
        })
    );
    assert_eq!(parse_dsh(r#"{"type":"text","text":""}"#), None);
    assert_eq!(
        parse_dsh(r#"{"type":"tool_call","name":"commit_and_stage"}"#),
        None
    );
    assert_eq!(
        parse_dsh(r#"{"type":"tool_result","name":"commit_and_stage"}"#),
        None
    );
    // The terminal reason is an object with a `kind`; only `completed` succeeds.
    assert_eq!(
        parse_dsh(
            r#"{"type":"final","sessionId":"sess-42","reason":{"kind":"completed"},"text":"done"}"#
        ),
        Some(AgentEvent::Finished { success: true })
    );
    assert_eq!(
        parse_dsh(r#"{"type":"final","sessionId":"sess-42","reason":null,"text":"done"}"#),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(
        parse_dsh(r#"{"type":"final","sessionId":"sess-42","text":"done"}"#),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(
        parse_dsh(r#"{"type":"final","sessionId":"sess-42","reason":"completed","text":"done"}"#),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(
        parse_dsh(
            r#"{"type":"final","sessionId":"sess-42","reason":{"kind":"error","error":{"code":"boom","message":"boom"}},"text":"done"}"#
        ),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(
        parse_dsh(
            r#"{"type":"final","sessionId":"sess-42","reason":{"kind":"something_new"},"text":"done"}"#
        ),
        Some(AgentEvent::Finished { success: false })
    );
    assert_eq!(
        parse_dsh(r#"{"type":"error","message":"bad request"}"#),
        Some(AgentEvent::Finished { success: false })
    );
}

#[test]
fn agy_and_dsh_workers_refuse_without_isolation_and_seatbelt_profile_covers_roots_and_dsh_ports() {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    for d in [&state, &state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake_cli = root.join(if cfg!(windows) {
        "fake-cli.cmd"
    } else {
        "fake-cli"
    });
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 31,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    assert!(matches!(
        agy_acp_worker(&ctx, Path::new("polyclaved"), None),
        Err(Error::IsolationUnavailable(Vendor::Agy))
    ));
    assert!(matches!(
        dsh_worker(&ctx, None),
        Err(Error::IsolationUnavailable(Vendor::Dsh))
    ));

    #[cfg(target_os = "macos")]
    {
        use polyclave_adapters::MacosSeatbeltIsolation;

        let dsh_home = root.join("user-dsh");
        let patch_dir = dsh_home.join("profiles").join("headless");
        std::fs::create_dir_all(&patch_dir).unwrap();
        std::fs::write(
            patch_dir.join("cordis.patch.yml"),
            "- id: providers\n  config:\n    lmstudio:\n      baseURL: http://localhost:1234/v1\n    mtplx:\n      baseURL: \"http://127.0.0.1:8000/v1\" # local\n    remote:\n      baseURL: https://api.example.com:8443/v1\n",
        )
        .unwrap();

        let iso = MacosSeatbeltIsolation::detect(&state)
            .expect("sandbox-exec on macOS")
            .with_dsh_home(dsh_home);

        let scratch = state.join("tmp/worker-31");
        let tmp_subpath = format!("(subpath \"{}\")", state.join("tmp").display());

        let agy_cmd = agy_acp_worker(&ctx, Path::new("polyclaved"), Some(&iso)).unwrap();
        assert_eq!(agy_cmd.executable, Path::new("/usr/bin/sandbox-exec"));
        assert_eq!(agy_cmd.args[0], "-p");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&scratch).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        assert!(agy_cmd
            .env
            .iter()
            .any(|(k, v)| k == "TMPDIR" && Path::new(v) == scratch));
        let agy_profile = agy_cmd.args[1].to_str().unwrap();
        for expected in [
            format!(
                "(subpath \"{}\")",
                state.join("isolated-homes/agy").display()
            ),
            format!("(subpath \"{}\")", work.display()),
            format!("(subpath \"{}\")", stage.join("polyclave-tmp").display()),
            format!("(subpath \"{}\")", scratch.display()),
            format!(
                "(deny file-write* (subpath \"{}\"))",
                work.join(".git").display()
            ),
            "(remote tcp \"localhost:4310\")".to_owned(),
        ] {
            assert!(
                agy_profile.contains(&expected),
                "agy profile missing {expected}: {agy_profile}"
            );
        }
        assert!(!agy_profile.contains(&format!("(subpath \"{}\")", stage.display())));
        assert!(!agy_profile.contains(&tmp_subpath));
        assert!(!agy_profile.contains("mcp-turn-"));
        assert!(!agy_profile.contains("dsh-patch-turn-"));
        assert!(!agy_profile.contains("localhost:1234"));

        let dsh_cmd = dsh_worker(&ctx, Some(&iso)).unwrap();
        assert_eq!(dsh_cmd.executable, Path::new("/usr/bin/sandbox-exec"));
        assert_eq!(dsh_cmd.args[0], "-p");
        assert!(dsh_cmd
            .env
            .iter()
            .any(|(k, v)| k == "TMPDIR" && Path::new(v) == scratch));
        let dsh_profile = dsh_cmd.args[1].to_str().unwrap();
        let own_patch = tmp_dsh_patch_path(&state, 31);
        for expected in [
            format!(
                "(subpath \"{}\")",
                state.join("isolated-homes/dsh").display()
            ),
            format!("(subpath \"{}\")", work.display()),
            format!("(subpath \"{}\")", stage.join("polyclave-tmp").display()),
            format!("(subpath \"{}\")", scratch.display()),
            format!("(literal \"{}\")", own_patch.display()),
            format!(
                "(deny file-write* (subpath \"{}\"))",
                work.join(".git").display()
            ),
            "(remote tcp \"localhost:4310\")".to_owned(),
            "(remote tcp \"localhost:1234\")".to_owned(),
            "(remote tcp \"localhost:8000\")".to_owned(),
        ] {
            assert!(
                dsh_profile.contains(&expected),
                "dsh profile missing {expected}: {dsh_profile}"
            );
        }
        assert!(!dsh_profile.contains(&format!("(subpath \"{}\")", stage.display())));
        assert!(!dsh_profile.contains(&tmp_subpath));
        assert!(!dsh_profile.contains("mcp-turn-"));
        assert!(!dsh_profile.contains("dsh-patch-turn-32"));
        assert!(!dsh_profile.contains("8443"));

        let _ = std::fs::remove_file(tmp_dsh_patch_path(&state, 31));
        let absent_dsh_iso = MacosSeatbeltIsolation::detect(&state)
            .unwrap()
            .with_dsh_home(root.join("missing-dsh-home"));
        let absent_cmd = dsh_worker(&ctx, Some(&absent_dsh_iso)).unwrap();
        let absent_profile = absent_cmd.args[1].to_str().unwrap();
        assert!(absent_profile.contains("(remote tcp \"localhost:4310\")"));
        assert!(!absent_profile.contains("localhost:1234"));
        assert!(!absent_profile.contains("localhost:8000"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_seatbelt_turn_scratch_blocks_other_turns_files() {
    use polyclave_adapters::MacosSeatbeltIsolation;
    use std::process::Command;

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_cli = root.join("fake-cli");
    for d in [&state, &state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let other_mcp = state.join("tmp/mcp-turn-99.json");
    let other_dsh = state.join("tmp/dsh-patch-turn-99.yml");
    let other_scratch = state.join("tmp/worker-99");
    std::fs::create_dir_all(&other_scratch).unwrap();
    std::fs::write(&other_mcp, b"secret-mcp").unwrap();
    std::fs::write(&other_dsh, b"secret-dsh").unwrap();
    std::fs::write(other_scratch.join("secret.txt"), b"secret-scratch").unwrap();

    let ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 31,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let iso = MacosSeatbeltIsolation::detect(&state).unwrap();
    for cmd in [
        agy_acp_worker(&ctx, Path::new("polyclaved"), Some(&iso)).unwrap(),
        dsh_worker(&ctx, Some(&iso)).unwrap(),
    ] {
        let profile = cmd.args[1].to_str().unwrap();
        let can_read = |path: &Path| {
            Command::new("/usr/bin/sandbox-exec")
                .args(["-p", profile, "/bin/cat"])
                .arg(path)
                .output()
                .unwrap()
                .status
                .success()
        };
        let can_write = |path: &Path| {
            Command::new("/usr/bin/sandbox-exec")
                .args(["-p", profile, "/usr/bin/touch"])
                .arg(path)
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(!can_read(&other_mcp));
        assert!(!can_read(&other_dsh));
        assert!(!can_read(&other_scratch.join("secret.txt")));
        assert!(!can_write(&other_mcp));
        assert!(!can_write(&other_dsh));
        assert!(!can_write(&state.join("tmp/injected")));
        assert!(can_write(&state.join("tmp/worker-31/ok")));
    }
}

#[test]
fn dsh_split_provider_model_handles_provider_slash_and_default_cases() {
    assert_eq!(
        dsh_split_provider_model("nvidia/z-ai/glm-5.3-flash"),
        Some(("nvidia", "z-ai/glm-5.3-flash"))
    );
    assert_eq!(
        dsh_split_provider_model("lmstudio/qwen3"),
        Some(("lmstudio", "qwen3"))
    );
    assert_eq!(
        dsh_split_provider_model("deepseek-reasoner"),
        Some(("deepseek-official", "deepseek-reasoner"))
    );
    assert_eq!(dsh_split_provider_model("default"), None);
    assert_eq!(dsh_split_provider_model("  default  "), None);
    assert_eq!(dsh_split_provider_model(""), None);
    assert_eq!(dsh_split_provider_model("   "), None);
    assert_eq!(dsh_split_provider_model("/model"), None);
    assert_eq!(dsh_split_provider_model("nvidia/"), None);

    let nvidia_yaml = render_dsh_patch_yaml(None, Some("nvidia/z-ai/glm-5.3-flash")).unwrap();
    assert!(nvidia_yaml.contains("- id: credentials\n  disabled: false\n"));
    assert!(nvidia_yaml.contains("provider: nvidia\n"));
    assert!(nvidia_yaml.contains("model: \"z-ai/glm-5.3-flash\"\n"));
}

#[test]
fn dsh_worker_links_credentials_yaml_layers_user_headless_patch_and_hides_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    let user_dsh = dir.path().join("user-dsh");
    let user_headless = user_dsh.join("profiles").join("headless");
    for d in [
        &state,
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &user_headless,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake_cli = dir.path().join(if cfg!(windows) {
        "fake-cli.cmd"
    } else {
        "fake-cli"
    });
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let secret = "secret-dsh-api-key-do-not-leak";
    std::fs::write(
        user_dsh.join(".credentials.yaml"),
        format!("token: {secret}\n"),
    )
    .unwrap();
    let user_patch = user_headless.join("cordis.patch.yml");
    std::fs::write(&user_patch, "- id: provider-nvidia\n  config: {}\n").unwrap();

    let ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 31,
        token: "fixture-turn-key",
        model: Some("nvidia/z-ai/glm-5.3-flash"),
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    // With user headless cordis.patch.yml: user patch precedes Polyclave overlay.
    let cmd = dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh)).unwrap();
    let isolated_creds = state.join("isolated-homes/dsh/.credentials.yaml");
    assert!(isolated_creds.exists());
    // Unix links the login file; Windows copies it as a private file.
    #[cfg(unix)]
    assert!(std::fs::symlink_metadata(&isolated_creds)
        .unwrap()
        .file_type()
        .is_symlink());
    let overlay = tmp_dsh_patch_path(&state, 31);
    let overlay_body = std::fs::read_to_string(&overlay).unwrap();
    assert!(overlay_body.contains("- id: credentials\n  disabled: false\n"));
    assert!(overlay_body.contains("provider: nvidia\n"));
    assert!(overlay_body.contains("model: \"z-ai/glm-5.3-flash\"\n"));
    assert!(!overlay_body.contains(secret));

    let args: Vec<_> = cmd.args.iter().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(
        &args[..6],
        [
            "--profile",
            "headless",
            "--patch",
            user_patch.to_str().unwrap(),
            "--patch",
            overlay.to_str().unwrap(),
        ]
    );
    assert_eq!(args[6], "--json");
    assert!(!args.iter().any(|a| a.contains(secret)));
    assert!(
        !cmd.env
            .iter()
            .any(|(k, v)| k.to_string_lossy().contains(secret)
                || v.to_string_lossy().contains(secret))
    );

    #[cfg(unix)]
    {
        let output = run_strict_fake_dsh(dir.path(), &cmd.args);
        assert!(
            output.status.success(),
            "strict fake dsh rejected layered patch args: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // Without user headless cordis.patch.yml: only Polyclave overlay is passed.
    std::fs::remove_file(&user_patch).unwrap();
    std::fs::remove_file(&overlay).unwrap();
    let cmd_no_user = dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh)).unwrap();
    let args_no_user: Vec<_> = cmd_no_user
        .args
        .iter()
        .map(|s| s.to_str().unwrap())
        .collect();
    assert_eq!(
        &args_no_user[..5],
        [
            "--profile",
            "headless",
            "--patch",
            overlay.to_str().unwrap(),
            "--json",
        ]
    );
    let layered =
        dsh_args_with_patches(&[&user_patch, &overlay], std::slice::from_ref(&work), None);
    let layered_strs: Vec<_> = layered.iter().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(&layered_strs[..6], &args[..6]);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_seatbelt_lets_confined_workers_stat_state_ancestors_and_agy_use_loopback_and_keychain() {
    use polyclave_adapters::MacosSeatbeltIsolation;
    use std::{
        io::BufRead,
        process::{Command, Stdio},
    };

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let home = root.join("home");
    let work = state.join("worktrees").join("r1-a1");
    let stage = state.join("staging").join("r1-a1.git");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_cli = root.join("fake-cli");
    for d in [&state.join("tmp"), &home, &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let sibling = state.join("tmp").join("mcp-turn-99.json");
    std::fs::write(&sibling, b"secret-mcp").unwrap();
    let own = work.join("own.txt");
    std::fs::write(&own, b"own").unwrap();

    let ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 41,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(home.clone());
    let keychain = format!(
        "(subpath \"{}\")",
        home.join("Library").join("Keychains").display()
    );
    let metadata_for = |profile: &str, dir: &Path| {
        let literal = format!("(literal \"{}\")", dir.display());
        profile
            .lines()
            .any(|l| l.starts_with("(allow file-read-metadata") && l.contains(&literal))
    };

    let agy = agy_acp_worker(&ctx, Path::new("polyclaved"), Some(&iso)).unwrap();
    let dsh = dsh_worker(&ctx, Some(&iso)).unwrap();
    for (name, cmd) in [("agy", &agy), ("dsh", &dsh)] {
        let profile = cmd.args[1].to_str().unwrap();
        for ancestor in [
            state.clone(),
            state.join("tmp"),
            state.join("worktrees"),
            state.join("staging"),
            state.join("isolated-homes"),
        ] {
            assert!(
                metadata_for(profile, &ancestor),
                "{name}: no metadata allowance for {}",
                ancestor.display()
            );
        }
        // Metadata only: the state root can be stat'ed but not listed, and a
        // sibling turn's file stays unreadable.
        let run = |args: &[&str], path: &Path| {
            Command::new("/usr/bin/sandbox-exec")
                .args(["-p", profile])
                .args(args)
                .arg(path)
                .output()
                .unwrap()
                .status
                .success()
        };
        // Positive control: the harness can read inside an allowed root.
        assert!(
            run(&["/bin/cat"], &own),
            "{name}: cannot read its own worktree"
        );
        assert!(run(&["/usr/bin/stat"], &state), "{name}: cannot stat state");
        assert!(!run(&["/bin/ls"], &state), "{name}: can list state");
        assert!(
            !run(&["/bin/cat"], &sibling),
            "{name}: can read a sibling turn file"
        );
    }

    let agy_profile = agy.args[1].to_str().unwrap();
    assert!(agy_profile.contains("(allow network-bind (local ip \"localhost:*\"))"));
    assert!(agy_profile.contains("(allow network-inbound (local ip \"localhost:*\"))"));
    assert!(!agy_profile.contains("(remote tcp \"localhost:*\")"));
    assert!(agy_profile.contains("(remote tcp \"localhost:4310\")"));
    let (dev_start, dev_end) = polyclave_adapters::dev_port_range_for_worktree(&work);
    for port in dev_start..=dev_end {
        assert!(
            agy_profile.contains(&format!("(remote tcp \"localhost:{port}\")")),
            "agy profile missing dev port {port}"
        );
    }
    assert!(
        !agy_profile.contains(&keychain),
        "agy must read its login keychain"
    );
    assert!(agy_profile.contains("(subpath \"/Library/Keychains\")"));
    assert!(agy_profile.contains("(subpath \"/System/Library/Keychains\")"));
    // The metadata allowance comes after the state read denial, so it applies.
    let deny_at = agy_profile.find("(deny file-read* (require-all").unwrap();
    let meta_at = agy_profile.find("(allow file-read-metadata").unwrap();
    assert!(meta_at > deny_at);

    let dsh_profile = dsh.args[1].to_str().unwrap();
    assert!(
        dsh_profile.contains(&keychain),
        "dsh keeps the keychain denial"
    );
    assert!(dsh_profile.contains("(allow network-bind (local ip \"localhost:*\"))"));
    assert!(!dsh_profile.contains("(remote tcp \"localhost:*\")"));
    let (dev_start, dev_end) = polyclave_adapters::dev_port_range_for_worktree(&work);
    for port in dev_start..=dev_end {
        assert!(
            dsh_profile.contains(&format!("(remote tcp \"localhost:{port}\")")),
            "dsh profile missing dev port {port}"
        );
    }

    // Claude: the same metadata allowance, keychain still denied, loopback allowed.
    let (_, claude_args) =
        WorkerIsolation::verified_command(&iso, &fake_cli, &[], &[work.clone(), stage.clone()])
            .unwrap();
    let claude_profile = claude_args[1].to_str().unwrap();
    assert!(metadata_for(claude_profile, &state));
    assert!(metadata_for(claude_profile, &state.join("worktrees")));
    assert!(claude_profile.contains(&keychain));
    assert!(claude_profile.contains("(allow network-bind (local ip \"localhost:*\"))"));
    assert!(!claude_profile.contains("pseudo-tty"));

    // Keep a separately allocated terminal alive while probing its slave.
    let mut other_session = Command::new("/usr/bin/script")
        .args(["-q", "/dev/null", "/bin/sh", "-c", "tty; read line"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut tty = String::new();
    std::io::BufReader::new(other_session.stdout.take().unwrap())
        .read_line(&mut tty)
        .unwrap();
    let tty = tty.trim();
    assert!(tty.starts_with("/dev/ttys"), "unexpected tty: {tty}");
    let probes = [("read", "exec 3<\"$1\""), ("write", "exec 3>\"$1\"")];
    for (operation, probe) in probes {
        assert!(
            Command::new("/bin/sh")
                .args(["-c", probe, "sh", tty])
                .status()
                .unwrap()
                .success(),
            "unconfined {operation} control failed"
        );
    }

    // agy and dsh run shell tools through a pseudo-terminal they allocate
    // themselves; other sessions' terminals stay out of reach.
    for (name, cmd) in [("agy", &agy), ("dsh", &dsh)] {
        let profile = cmd.args[1].to_str().unwrap();
        assert!(profile.contains("(allow pseudo-tty)"), "{name}");
        assert!(
            profile.contains("(extension \"com.apple.sandbox.pty\")"),
            "{name}: tty access must be scoped to its own ptys"
        );
        let out = Command::new("/usr/bin/sandbox-exec")
            .args([
                "-p",
                profile,
                "/usr/bin/script",
                "-q",
                "/dev/null",
                "/bin/echo",
                "pty-ok",
            ])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("pty-ok"),
            "{name}: cannot open its own pty: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    for (name, profile) in [
        ("agy", agy.args[1].to_str().unwrap()),
        ("dsh", dsh.args[1].to_str().unwrap()),
        ("claude", claude_profile),
    ] {
        for (operation, probe) in probes {
            let other = Command::new("/usr/bin/sandbox-exec")
                .args(["-p", profile, "/bin/sh", "-c", probe, "sh", tty])
                .output()
                .unwrap();
            assert!(
                !other.status.success(),
                "{name}: opened another session's tty for {operation}"
            );
        }
    }
    drop(other_session.stdin.take());
    other_session.wait().unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn macos_seatbelt_allows_loopback_and_http_for_every_vendor() {
    use polyclave_adapters::MacosSeatbeltIsolation;
    use std::io::BufRead;
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let fake_cli = root.join("fake-cli");
    for d in [&state, &state.join("tmp"), &work, &stage] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let iso = MacosSeatbeltIsolation::detect(&state).expect("sandbox-exec on macOS");

    let mcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mcp_port = mcp_listener.local_addr().unwrap().port();
    let outside_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let outside_port = outside_listener.local_addr().unwrap().port();
    let (dev_start, dev_end) = polyclave_adapters::dev_port_range_for_worktree(&work);
    assert!(
        !(dev_start..=dev_end).contains(&outside_port) && outside_port != mcp_port,
        "test ephemeral outside port {outside_port} collided with dev/mcp ports"
    );
    let mcp_url = format!("http://127.0.0.1:{mcp_port}/mcp");

    let scratch = root.join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let render_and_write = |vendor: Vendor, name: &str| {
        // Claude takes (worktree, staging); every other vendor takes
        // (worktree, staging, scratch).
        let roots: &[std::path::PathBuf] = if vendor == Vendor::Claude {
            &[work.clone(), stage.clone()]
        } else {
            &[work.clone(), stage.clone(), scratch.clone()]
        };
        let (_, args) = iso
            .verified_worker_command_for(vendor, &fake_cli, &[], roots, None, &mcp_url)
            .unwrap();
        let profile = args[1].to_str().unwrap();
        let path = root.join(format!("{name}.sb"));
        std::fs::write(&path, profile).unwrap();
        path
    };

    let run_py = |profile_path: &Path, script: &str| {
        Command::new("/bin/sh")
            .args([
                "-c",
                "exec /usr/bin/sandbox-exec -p \"$(cat \"$1\")\" /usr/bin/python3 -c \"$2\"",
                "sh",
            ])
            .arg(profile_path)
            .arg(script)
            .output()
            .unwrap()
    };

    let loopback_accept_py = format!(
        "\
import errno, socket, threading
srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
for p in range({dev_start}, {dev_end} + 1):
    try:
        srv.bind(('127.0.0.1', p))
        break
    except OSError:
        continue
else:
    raise RuntimeError('no free port in dev range')
srv.listen(1)
port = srv.getsockname()[1]
def client():
    c = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    c.connect(('127.0.0.1', port))
    c.close()
t = threading.Thread(target=client)
t.start()
conn, _ = srv.accept()
conn.close()
srv.close()
t.join()

# MCP port connects.
m = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
m.connect(('127.0.0.1', {mcp_port}))
m.close()

# Loopback listener outside the dev range and MCP port is refused with EPERM.
o = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
o.setblocking(False)
try:
    err_out = o.connect_ex(('127.0.0.1', {outside_port}))
finally:
    o.close()
assert err_out == errno.EPERM, f'outside-range loopback unexpectedly allowed: {{err_out}}'
"
    );

    let outbound_checks_py = "\
import errno, socket
def check_tcp(host, port):
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.setblocking(False)
    try:
        return s.connect_ex((host, port))
    finally:
        s.close()

err_80 = check_tcp('192.0.2.1', 80)
assert err_80 != errno.EPERM, f'port 80 refused: {err_80}'

err_8080 = check_tcp('192.0.2.1', 8080)
assert err_8080 == errno.EPERM, f'port 8080 unexpectedly allowed: {err_8080}'

u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
u.setblocking(False)
try:
    err_lo = u.connect_ex(('127.0.0.1', 53))
finally:
    u.close()
assert err_lo == errno.EPERM, f'loopback UDP by IP unexpectedly allowed: {err_lo}'
";

    let bind_wildcard_py = "\
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
try:
    s.bind(('0.0.0.0', 0))
except PermissionError:
    raise SystemExit(0)
raise SystemExit(1)
";

    for (vendor, name) in [
        (Vendor::Claude, "claude"),
        (Vendor::Dsh, "dsh"),
        (Vendor::Agy, "agy"),
    ] {
        let profile_path = render_and_write(vendor, name);
        let loopback = run_py(&profile_path, &loopback_accept_py);
        assert!(
            loopback.status.success(),
            "{name}: loopback bind+accept failed: {}",
            String::from_utf8_lossy(&loopback.stderr)
        );
        let outbound = run_py(&profile_path, outbound_checks_py);
        assert!(
            outbound.status.success(),
            "{name}: outbound check failed: {}",
            String::from_utf8_lossy(&outbound.stderr)
        );
    }

    // agy's language server binds an ephemeral loopback port (127.0.0.1:0) and
    // accepts connections; verify random loopback bind+accept works under the
    // rendered agy profile while outbound connect to an outside listener is EPERM.
    {
        let agy_profile_path = render_and_write(Vendor::Agy, "agy-ephemeral");
        let agy_profile = std::fs::read_to_string(&agy_profile_path).unwrap();
        let py_script = format!(
            "\
import errno, socket
srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.bind(('127.0.0.1', 0))
srv.listen(1)
print(srv.getsockname()[1], flush=True)
conn, _ = srv.accept()
conn.close()
srv.close()

o = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
o.setblocking(False)
try:
    err_out = o.connect_ex(('127.0.0.1', {outside_port}))
finally:
    o.close()
assert err_out == errno.EPERM, f'outside-range loopback unexpectedly allowed: {{err_out}}'
"
        );
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "exec /usr/bin/sandbox-exec -p \"$1\" /usr/bin/python3 -c \"$2\"",
                "sh",
                &agy_profile,
                &py_script,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut port_line = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut port_line)
            .unwrap();
        let ephemeral_port: u16 = port_line.trim().parse().expect("ephemeral port on stdout");
        std::net::TcpStream::connect(("127.0.0.1", ephemeral_port)).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "agy random loopback bind+accept / outside EPERM failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    for (vendor, name) in [
        (Vendor::Claude, "claude"),
        (Vendor::Dsh, "dsh"),
        (Vendor::Agy, "agy"),
        (Vendor::Codex, "codex"),
    ] {
        let profile_path = render_and_write(vendor, name);
        // Seatbelt's `(local ip "localhost:*")` covers a bind to any local address, so a
        // wildcard bind is *not* refused by the loopback rule. That is recorded as a known
        // limitation in PLAN-ISSUES.md rather than asserted as if it were contained: what
        // the rule buys is a Worker dev server that answers on loopback; what it does not
        // buy is isolation from the machine's other interfaces.
        let wildcard = run_py(&profile_path, bind_wildcard_py);
        let _ = (vendor, wildcard);
    }
}

#[test]
fn dev_port_range_is_deterministic_per_run_and_claude_worker_exports_env() {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work_r1_a1 = state.join("worktrees").join("r1-a1");
    let work_r1_a2 = state.join("worktrees").join("r1-a2");
    let work_r2_a1 = state.join("worktrees").join("r2-a1");
    let stage = state.join("staging").join("r1-a1.git");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    for d in [
        &state.join("tmp"),
        &work_r1_a1,
        &work_r1_a2,
        &work_r2_a1,
        &stage,
        &primary,
        &mirror,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }

    let (s1, e1) = polyclave_adapters::dev_port_range_for_worktree(&work_r1_a1);
    let (s1_a2, e1_a2) = polyclave_adapters::dev_port_range_for_worktree(&work_r1_a2);
    let (s2, e2) = polyclave_adapters::dev_port_range_for_worktree(&work_r2_a1);
    assert!(s1 >= 42000 && e1 < 48000 && e1 == s1 + 19);
    assert_eq!((s1, e1), (s1_a2, e1_a2));
    assert_ne!((s1, e1), (s2, e2));

    let fake_cli = root.join(if cfg!(windows) {
        "fake-cli.cmd"
    } else {
        "fake-cli"
    });
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work_r1_a1,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 77,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let isolation = MockWorkerIsolation;
    let cmd = claude_worker(&ctx, Uuid::new_v4(), Some(&isolation)).unwrap();
    let expected_range = format!("{s1}-{e1}");
    let expected_port = s1.to_string();
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "POLYCLAVE_DEV_PORTS" && v == expected_range.as_str()));
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "PORT" && v == expected_port.as_str()));

    #[cfg(target_os = "macos")]
    {
        let iso = polyclave_adapters::MacosSeatbeltIsolation::detect(&state).unwrap();
        let iso_ctx = WorkerContext {
            turn_id: 78,
            codex_service_tier: None,
            ..ctx
        };
        let claude_cmd = claude_worker(&iso_ctx, Uuid::new_v4(), Some(&iso)).unwrap();
        let profile = claude_cmd.args[1].to_str().unwrap();
        assert!(!profile.contains("(remote tcp \"localhost:*\")"));
        assert!(profile.contains("(remote tcp \"localhost:4310\")"));
        for port in s1..=e1 {
            assert!(
                profile.contains(&format!("(remote tcp \"localhost:{port}\")")),
                "claude profile missing dev port {port}"
            );
        }
    }
}

#[test]
fn agy_and_dsh_narrow_staging_write_scope_to_polyclave_tmp_while_claude_keeps_rule() {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("worktrees").join("r9-a1");
    let stage = root.join("staging").join("r9-a1.git");
    let stage_tmp = stage.join("polyclave-tmp");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    for d in [&state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake_cli = root.join(if cfg!(windows) {
        "fake-cli.cmd"
    } else {
        "fake-cli"
    });
    std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let ctx = WorkerContext {
        executable: &fake_cli,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 91,
        token: "fixture-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let isolation = MockWorkerIsolation;

    let agy_cmd = agy_acp_worker(&ctx, Path::new("polyclaved"), Some(&isolation)).unwrap();
    let agy_add_dirs: Vec<&Path> = agy_cmd
        .args
        .windows(2)
        .filter(|w| w[0] == "--add-dir")
        .map(|w| Path::new(&w[1]))
        .collect();
    assert_eq!(agy_add_dirs, vec![stage_tmp.as_path()]);

    let dsh_cmd = dsh_worker(&ctx, Some(&isolation)).unwrap();
    let dsh_add_dirs: Vec<&Path> = dsh_cmd
        .args
        .windows(2)
        .filter(|w| w[0] == "--add-dir")
        .map(|w| Path::new(&w[1]))
        .collect();
    assert_eq!(dsh_add_dirs, vec![work.as_path(), stage_tmp.as_path()]);

    #[cfg(target_os = "macos")]
    {
        let iso = polyclave_adapters::MacosSeatbeltIsolation::detect(&state).unwrap();
        let agy_iso = agy_acp_worker(
            &WorkerContext {
                turn_id: 92,
                codex_service_tier: None,
                ..ctx
            },
            Path::new("polyclaved"),
            Some(&iso),
        )
        .unwrap();
        let dsh_iso = dsh_worker(
            &WorkerContext {
                turn_id: 93,
                codex_service_tier: None,
                ..ctx
            },
            Some(&iso),
        )
        .unwrap();
        let claude_iso = claude_worker(
            &WorkerContext {
                turn_id: 94,
                codex_service_tier: None,
                ..ctx
            },
            Uuid::new_v4(),
            Some(&iso),
        )
        .unwrap();

        let check_py = "\
import errno, os, sys
allowed_dir, blocked_file = sys.argv[1], sys.argv[2]
with open(os.path.join(allowed_dir, 'ok.txt'), 'w') as f:
    f.write('ok')
try:
    with open(blocked_file, 'w') as f:
        f.write('escape')
    raise SystemExit('unexpectedly wrote outside polyclave-tmp')
except PermissionError as e:
    assert e.errno == errno.EPERM, f'expected EPERM, got {e.errno}'
";
        for (name, cmd) in [("agy", agy_iso), ("dsh", dsh_iso), ("claude", claude_iso)] {
            let profile = cmd.args[1].to_str().unwrap();
            let allowed = if name == "claude" {
                let tmp = cmd
                    .env
                    .iter()
                    .find(|(key, _)| key == "CLAUDE_CODE_TMPDIR")
                    .unwrap();
                let dir = PathBuf::from(&tmp.1);
                assert_eq!(dir.parent().unwrap(), stage_tmp);
                assert!(!profile.contains(&format!("(subpath \"{}\")", stage_tmp.display())));
                dir
            } else {
                stage_tmp.clone()
            };
            assert!(
                !profile.contains(&format!("(subpath \"{}\")", stage.display())),
                "{name} profile must not grant whole staging repo"
            );
            assert!(
                profile.contains(&format!("(subpath \"{}\")", allowed.display())),
                "{name} profile must grant its private staging temp"
            );
            let out = std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", profile, "/usr/bin/python3", "-c", check_py])
                .arg(&allowed)
                .arg(stage.join(format!("escape-{name}.txt")))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name} sandboxed staging check failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

/// Writes a login fixture into a home without ever writing the person's own file.
///
/// `prepare_isolated_home` links a home's login to the person's file (a symlink), so a
/// plain `fs::write` would follow the link and destroy real credentials — which is exactly
/// how the dsh login was overwritten once. This removes any existing entry first (an unlink
/// of the link, never of its target) and only then writes a regular file, so a machine with
/// real logins is as safe as a bare CI runner.
#[cfg(target_os = "macos")]
fn write_login_fixture(home: &std::path::Path, login_file: &str, content: &[u8]) {
    std::fs::create_dir_all(home).unwrap();
    assert!(
        !std::fs::symlink_metadata(home)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false),
        "refusing to write a fixture into the symlinked home {}",
        home.display()
    );
    let path = home.join(login_file);
    if let Ok(meta) = std::fs::symlink_metadata(&path) {
        assert!(
            !meta.file_type().is_dir(),
            "refusing to replace the directory {}",
            path.display()
        );
        std::fs::remove_file(&path).unwrap();
    }
    std::fs::write(&path, content).unwrap();
}

#[test]
fn worker_and_hub_homes_are_separate_and_sandbox_refuses_hub_home_writes() {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("worktrees").join("r10-a1");
    let stage = root.join("staging").join("r10-a1.git");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let user_src = root.join("user-src");
    for d in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &user_src,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    for (file, contents) in [
        ("auth.json", "{\"token\":\"codex-login\"}"),
        (".credentials.json", "{\"token\":\"claude-login\"}"),
        ("oauth_creds.json", "{\"token\":\"agy-login\"}"),
        (".credentials.yaml", "token: dsh-login\n"),
    ] {
        std::fs::write(user_src.join(file), contents).unwrap();
    }

    for (vendor, login_file, env_key) in [
        (Vendor::Codex, "auth.json", "CODEX_HOME"),
        (Vendor::Claude, ".credentials.json", "CLAUDE_CONFIG_DIR"),
        (Vendor::Agy, "oauth_creds.json", "GEMINI_HOME"),
        (Vendor::Dsh, ".credentials.yaml", "DSH_HOME"),
    ] {
        let worker_home = prepare_isolated_home_from(&state, vendor, Some(&user_src)).unwrap();
        let hub_home = prepare_hub_home_from(&state, vendor, Some(&user_src)).unwrap();
        assert_ne!(worker_home, hub_home);
        assert!(worker_home.ends_with(format!(
            "isolated-homes/{}",
            vendor_capabilities(vendor).cli_name
        )));
        assert!(hub_home.ends_with(format!(
            "hub-homes/{}",
            vendor_capabilities(vendor).cli_name
        )));
        assert_eq!(
            std::fs::read_to_string(worker_home.join(login_file)).unwrap(),
            std::fs::read_to_string(user_src.join(login_file)).unwrap()
        );
        assert_eq!(
            std::fs::read_to_string(hub_home.join(login_file)).unwrap(),
            std::fs::read_to_string(user_src.join(login_file)).unwrap()
        );

        // An unsandboxed Hub reads its login from its own home, resolved through the same
        // environment variable the Hub's process would see. Read in-process: a spawned
        // helper would have to be a platform binary, and this assertion is worth keeping on
        // every platform.
        // The daemon hands the Hub its home through the vendor's environment variable; the
        // test process's own value is the person's, so the assertion is on the directory
        // provisioning returned, which is what that variable is set to at launch.
        assert_ne!(hub_home, worker_home);
        assert!(
            hub_home.join(login_file).is_file(),
            "{env_key} would point at {hub_home:?}, which must hold its own login"
        );
        assert_eq!(
            std::fs::read_to_string(hub_home.join(login_file)).unwrap(),
            std::fs::read_to_string(user_src.join(login_file)).unwrap()
        );
    }

    #[cfg(target_os = "macos")]
    {
        let fake_cli = root.join("fake-cli");
        std::fs::write(&fake_cli, "#!/bin/sh\nexit 0\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let ctx = WorkerContext {
            executable: &fake_cli,
            state_dir: &state,
            worktree: &work,
            staging: &stage,
            primary_repo: &primary,
            final_mirror: &mirror,
            mcp_url: "http://127.0.0.1:4310/mcp",
            turn_id: 92,
            token: "fixture-turn-key",
            model: None,
            reasoning_effort: None,
            codex_service_tier: None,
            thread: None,
        };
        let iso = polyclave_adapters::MacosSeatbeltIsolation::detect(&state).unwrap();
        let check_py = "\
import errno, os, sys
worker_home, hub_home, login_file = sys.argv[1], sys.argv[2], sys.argv[3]
assert open(os.path.join(worker_home, login_file)).read()
with open(os.path.join(worker_home, 'worker-marker.txt'), 'w') as f:
    f.write('ok')
for mode in ('w', 'r'):
    try:
        open(os.path.join(hub_home, 'probe.txt' if mode == 'w' else login_file), mode).close()
        raise SystemExit(f'unexpected {mode} access to hub home')
    except PermissionError as e:
        assert e.errno == errno.EPERM, f'expected EPERM on {mode}, got {e.errno}'
";
        for (vendor, login_file, cmd) in [
            (
                Vendor::Claude,
                ".credentials.json",
                claude_worker(&ctx, Uuid::new_v4(), Some(&iso)).unwrap(),
            ),
            (
                Vendor::Agy,
                "oauth_creds.json",
                agy_acp_worker(
                    &WorkerContext {
                        turn_id: 95,
                        codex_service_tier: None,
                        ..ctx
                    },
                    Path::new("polyclaved"),
                    Some(&iso),
                )
                .unwrap(),
            ),
            (
                Vendor::Dsh,
                ".credentials.yaml",
                dsh_worker(
                    &WorkerContext {
                        turn_id: 96,
                        codex_service_tier: None,
                        ..ctx
                    },
                    Some(&iso),
                )
                .unwrap(),
            ),
        ] {
            let profile = cmd.args[1].to_str().unwrap();
            let vendor_name = vendor_capabilities(vendor).cli_name;
            let shared = state.join("isolated-homes").join(vendor_name);
            let worker_home = if vendor == Vendor::Claude {
                let (_, home) = cmd
                    .env
                    .iter()
                    .find(|(key, _)| key == "CLAUDE_CONFIG_DIR")
                    .unwrap();
                let turn = PathBuf::from(home);
                assert!(turn.starts_with(state.join("tmp/worker-92")));
                assert!(!profile.contains(&format!("(subpath \"{}\")", shared.display())));
                turn
            } else {
                shared
            };
            let hub_home = state.join("hub-homes").join(vendor_name);
            // A fresh state directory has no homes, so stand them up the way a Run finds
            // them — but never through a symlink: `prepare_isolated_link` may point the
            // Worker's home at the real `~/.<vendor>`, and writing there would destroy the
            // person's login. Only a directory that is not a symlink is ours to populate.
            write_login_fixture(&worker_home, login_file, b"worker-login");
            write_login_fixture(&hub_home, login_file, b"hub-login");
            let out = std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", profile, "/usr/bin/python3", "-c", check_py])
                .arg(&worker_home)
                .arg(&hub_home)
                .arg(login_file)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{vendor_name} sandboxed home separation check failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn each_vendor_reads_only_its_own_credential_and_keeps_package_configs_readable() {
    use polyclave_adapters::{vendor_capabilities, MacosSeatbeltIsolation, WorkerIsolation};
    use polyclave_proto::Vendor;
    use std::process::Command;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("worktrees").join("r11-a1");
    let stage = root.join("staging").join("r11-a1.git");
    let scratch = state.join("tmp/turn-1");
    let fake_home = root.join("fake-home");
    for d in [&state, &work, &stage, &scratch, &fake_home] {
        std::fs::create_dir_all(d).unwrap();
    }

    let vendor_creds = [
        (Vendor::Claude, fake_home.join(".claude/.credentials.json")),
        (Vendor::Codex, fake_home.join(".codex/auth.json")),
        (Vendor::Agy, fake_home.join(".gemini/oauth_creds.json")),
        (Vendor::Dsh, fake_home.join(".dsh/.credentials.yaml")),
    ];
    let always_denied = [
        fake_home.join(".zsh_history"),
        fake_home.join(".bash_history"),
        fake_home.join("Library/Cookies/Cookies.binarycookies"),
        fake_home.join("Library/Mail/V10/test.mbox"),
        fake_home.join("Library/Messages/chat.db"),
        fake_home.join("Library/Safari/Bookmarks.plist"),
        fake_home.join("Library/Application Support/Google/Chrome/Default/Cookies"),
    ];
    let pkg_configs = [
        fake_home.join(".npmrc"),
        fake_home.join(".cargo/config.toml"),
        fake_home.join("pip.conf"),
        fake_home.join(".config/pip/pip.conf"),
    ];
    for file in vendor_creds
        .iter()
        .map(|(_, p)| p)
        .chain(always_denied.iter())
        .chain(pkg_configs.iter())
    {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"fixture-data").unwrap();
    }

    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(fake_home.clone())
        .with_dsh_home(fake_home.join(".dsh"));
    let fake_cli = Path::new("/usr/bin/python3");
    let mcp_url = "http://127.0.0.1:4310/mcp";
    let config = state.join("tmp/mcp-turn-1.json");

    let check_py = "\
import errno, json, sys
spec = json.loads(sys.argv[1])
for path in spec['allow']:
    with open(path, 'rb') as f:
        assert f.read() == b'fixture-data', f'unexpected content in {path}'
for path in spec['deny']:
    try:
        with open(path, 'rb') as f:
            f.read()
        raise SystemExit(f'sandbox unexpectedly allowed reading {path}')
    except PermissionError as e:
        assert e.errno == errno.EPERM, f'expected EPERM for {path}, got {e.errno}'
";

    for &(vendor, ref own_cred) in &vendor_creds {
        let vendor_name = vendor_capabilities(vendor).cli_name;
        let roots: Vec<PathBuf> = if vendor == Vendor::Claude {
            vec![work.clone(), stage.clone()]
        } else {
            vec![work.clone(), stage.clone(), scratch.clone()]
        };
        let (exe, args) = iso
            .verified_worker_command_for(
                vendor,
                fake_cli,
                &[],
                &roots,
                (vendor == Vendor::Claude).then_some(config.as_path()),
                mcp_url,
            )
            .unwrap();
        let profile = args[1].to_str().unwrap();

        let mut allow: Vec<String> = vec![own_cred.display().to_string()];
        allow.extend(pkg_configs.iter().map(|p| p.display().to_string()));
        let mut deny: Vec<String> = vendor_creds
            .iter()
            .filter(|(v, _)| *v != vendor)
            .map(|(_, p)| p.display().to_string())
            .collect();
        deny.extend(always_denied.iter().map(|p| p.display().to_string()));

        let spec = serde_json::json!({ "allow": allow, "deny": deny }).to_string();
        let out = Command::new(&exe)
            .args(["-p", profile, "/usr/bin/python3", "-c", check_py, &spec])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{vendor_name} credential isolation check failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn agy_reads_its_unified_login_and_other_vendors_do_not() {
    use polyclave_adapters::{MacosSeatbeltIsolation, WorkerIsolation};
    use polyclave_proto::Vendor;
    use std::process::Command;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("worktrees").join("r13-a1");
    let stage = root.join("staging").join("r13-a1.git");
    let scratch = state.join("tmp/turn-1");
    let fake_home = root.join("fake-home");
    for d in [&state, &work, &stage, &scratch, &fake_home] {
        std::fs::create_dir_all(d).unwrap();
    }
    // agy's unified login needs this marker and token besides the old token.
    let unified = [
        fake_home.join(".gemini/antigravity-unified-session"),
        fake_home.join(".gemini/antigravity-cli/antigravity-oauth-token-unified"),
    ];
    let history = fake_home.join(".gemini/antigravity-cli/conversation_summaries.db");
    for file in unified.iter().chain([&history]) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"fixture-data").unwrap();
    }
    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(fake_home.clone())
        .with_dsh_home(fake_home.join(".dsh"));
    let check_py = "\
import errno, json, sys
spec = json.loads(sys.argv[1])
for path in spec['allow']:
    with open(path, 'rb') as f:
        assert f.read() == b'fixture-data', path
for path in spec['deny']:
    try:
        open(path, 'rb').read()
        raise SystemExit(f'sandbox unexpectedly allowed reading {path}')
    except PermissionError as e:
        assert e.errno == errno.EPERM, path
";
    let paths = |list: &[&PathBuf]| {
        list.iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
    };
    for (vendor, allow, deny) in [
        (
            Vendor::Agy,
            paths(&[&unified[0], &unified[1]]),
            paths(&[&history]),
        ),
        (
            Vendor::Codex,
            vec![],
            paths(&[&unified[0], &unified[1], &history]),
        ),
    ] {
        let (exe, args) = iso
            .verified_worker_command_for(
                vendor,
                Path::new("/usr/bin/python3"),
                &[],
                &[work.clone(), stage.clone(), scratch.clone()],
                None,
                "http://127.0.0.1:4310/mcp",
            )
            .unwrap();
        let spec = serde_json::json!({ "allow": allow, "deny": deny }).to_string();
        let out = Command::new(&exe)
            .args([
                "-p",
                args[1].to_str().unwrap(),
                "/usr/bin/python3",
                "-c",
                check_py,
                &spec,
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{vendor:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_profiles_derive_vendor_credential_denials_from_one_table() {
    use polyclave_adapters::{MacosSeatbeltIsolation, WorkerIsolation};
    use polyclave_proto::Vendor;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("worktrees/r12-a1");
    let stage = root.join("staging/r12-a1.git");
    let scratch = root.join("tmp/turn-1");
    let fake_home = root.join("fake-home");
    for d in [&state, &work, &stage, &scratch, &fake_home] {
        std::fs::create_dir_all(d).unwrap();
    }
    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(fake_home.clone())
        .with_dsh_home(fake_home.join(".dsh"));
    let fake_cli = Path::new("/usr/bin/true");
    let mcp_url = "http://127.0.0.1:4310/mcp";
    let config = state.join("tmp/mcp-turn-1.json");

    let cases = [
        (Vendor::Claude, ".claude"),
        (Vendor::Codex, ".codex"),
        (Vendor::Agy, ".gemini"),
        (Vendor::Dsh, ".dsh"),
    ];
    for &(vendor, own_rel) in &cases {
        let roots: Vec<PathBuf> = if vendor == Vendor::Claude {
            vec![work.clone(), stage.clone()]
        } else {
            vec![work.clone(), stage.clone(), scratch.clone()]
        };
        let (_, args) = iso
            .verified_worker_command_for(
                vendor,
                fake_cli,
                &[],
                &roots,
                (vendor == Vendor::Claude).then_some(config.as_path()),
                mcp_url,
            )
            .unwrap();
        let profile = args[1].to_str().unwrap();
        let sensitive_line = profile
            .lines()
            .find(|line| line.contains("(deny file-read* (subpath \"/Library/Keychains\")"))
            .expect("sensitive_reads line missing");

        assert!(
            !sensitive_line.contains(&format!(
                "(subpath \"{}\")",
                fake_home.join(own_rel).display()
            )),
            "{vendor:?} must not deny its own {own_rel}"
        );
        for &(other, other_rel) in &cases {
            if other != vendor {
                assert!(
                    sensitive_line.contains(&format!(
                        "(subpath \"{}\")",
                        fake_home.join(other_rel).display()
                    )),
                    "{vendor:?} must deny {other:?}'s {other_rel}"
                );
            }
        }
        for shared in [
            ".zsh_history",
            ".bash_history",
            "Library/Cookies",
            "Library/Mail",
            "Library/Messages",
            "Library/Safari",
            "Library/Application Support/Google/Chrome",
        ] {
            assert!(
                sensitive_line.contains(&fake_home.join(shared).display().to_string()),
                "{vendor:?} missing shared denial {shared}"
            );
        }
        for pkg in [".npmrc", ".cargo", "pip.conf", ".config/pip"] {
            assert!(
                !sensitive_line.contains(pkg),
                "{vendor:?} must not deny package-manager config {pkg}"
            );
        }
    }
}

/// Regression for the overwritten dsh login: provisioning links a home's login to the
/// person's own file, and no fixture may ever write through that link.
#[cfg(unix)]
#[test]
fn provisioning_a_home_never_lets_a_fixture_write_the_users_login() {
    let dir = tempfile::tempdir().unwrap();
    let user_home = dir.path().join("user-home");
    std::fs::create_dir_all(&user_home).unwrap();
    let sentinel = user_home.join(".credentials.yaml");
    std::fs::write(&sentinel, b"real-login-do-not-touch\n").unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();

    // The real provisioning path, with the person's directory as its source.
    let home =
        polyclave_adapters::prepare_isolated_home_from(&state, Vendor::Dsh, Some(&user_home))
            .expect("provision dsh home");
    let linked = home.join(".credentials.yaml");
    assert!(
        std::fs::symlink_metadata(&linked)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false),
        "provisioning is expected to link the login, not copy it"
    );

    // The helper unlinks the link and writes a regular file; the person's file keeps its
    // bytes, because an unlink removes the link, never its target.
    write_login_fixture(&home, ".credentials.yaml", b"fixture");
    assert_eq!(std::fs::read(&linked).unwrap(), b"fixture");
    assert!(
        !std::fs::symlink_metadata(&linked)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false),
        "the fixture must replace the link with a regular file"
    );
    assert_eq!(
        std::fs::read(&sentinel).unwrap(),
        b"real-login-do-not-touch\n",
        "the user's login must be byte-identical"
    );

    // And a home that is not a symlink still accepts a fixture.
    let plain = dir.path().join("plain-home");
    write_login_fixture(&plain, ".credentials.yaml", b"fixture");
    assert_eq!(
        std::fs::read(plain.join(".credentials.yaml")).unwrap(),
        b"fixture"
    );
}

#[test]
fn prepare_hub_home_copies_dsh_session_state_idempotently_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let user_src = dir.path().join("user-dsh");
    let iso_dsh = state.join("isolated-homes").join("dsh");
    let iso_sessions = iso_dsh.join("sessions");
    let iso_cache = iso_dsh.join("llm-deepseek");
    std::fs::create_dir_all(&user_src).unwrap();
    std::fs::create_dir_all(&iso_sessions).unwrap();
    std::fs::create_dir_all(&iso_cache).unwrap();

    let src_s1 = iso_sessions.join("s1.json");
    let src_cache = iso_cache.join("cache.bin");
    let s1_bytes = br#"{"id":"s1","messages":[]}"#;
    let cache_bytes = b"\x00\x01\x02deepseek-cache";
    std::fs::write(&src_s1, s1_bytes).unwrap();
    std::fs::write(&src_cache, cache_bytes).unwrap();

    let src_s1_mtime = std::fs::metadata(&src_s1).unwrap().modified().unwrap();
    let src_cache_mtime = std::fs::metadata(&src_cache).unwrap().modified().unwrap();

    let hub_home = prepare_hub_home_from(&state, Vendor::Dsh, Some(&user_src)).unwrap();
    let dst_s1 = hub_home.join("sessions").join("s1.json");
    let dst_cache = hub_home.join("llm-deepseek").join("cache.bin");

    assert_eq!(std::fs::read(&dst_s1).unwrap(), s1_bytes);
    assert_eq!(std::fs::read(&dst_cache).unwrap(), cache_bytes);
    assert_eq!(std::fs::read(&src_s1).unwrap(), s1_bytes);
    assert_eq!(std::fs::read(&src_cache).unwrap(), cache_bytes);
    assert_eq!(
        std::fs::metadata(&src_s1).unwrap().modified().unwrap(),
        src_s1_mtime
    );
    assert_eq!(
        std::fs::metadata(&src_cache).unwrap().modified().unwrap(),
        src_cache_mtime
    );

    let dst_s1_mtime = std::fs::metadata(&dst_s1).unwrap().modified().unwrap();
    let dst_cache_mtime = std::fs::metadata(&dst_cache).unwrap().modified().unwrap();

    // A second call must be a no-op: destination mtimes stay identical.
    prepare_hub_home_from(&state, Vendor::Dsh, Some(&user_src)).unwrap();
    assert_eq!(
        std::fs::metadata(&dst_s1).unwrap().modified().unwrap(),
        dst_s1_mtime
    );
    assert_eq!(
        std::fs::metadata(&dst_cache).unwrap().modified().unwrap(),
        dst_cache_mtime
    );

    // An existing destination file with different bytes keeps its bytes.
    let existing_bytes = br#"{"id":"s1","messages":["hub-only"]}"#;
    std::fs::write(&dst_s1, existing_bytes).unwrap();
    prepare_hub_home_from(&state, Vendor::Dsh, Some(&user_src)).unwrap();
    assert_eq!(std::fs::read(&dst_s1).unwrap(), existing_bytes);
}

#[test]
fn prepare_hub_home_succeeds_when_vendor_has_no_isolated_state() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();

    for vendor in [Vendor::Codex, Vendor::Claude, Vendor::Agy, Vendor::Dsh] {
        let hub_home = prepare_hub_home_from(&state, vendor, None).unwrap();
        assert!(hub_home.is_dir());
        assert!(hub_home.join("skills").is_dir());
        assert!(
            hub_home.join(".migrated-from-isolated").is_file(),
            "vendor {vendor:?} without isolated state should still receive migration marker"
        );
    }

    // Creating isolated state after the initial migration must not be copied on
    // subsequent prepare_hub_home_from calls.
    let late_sessions = state.join("isolated-homes").join("dsh").join("sessions");
    std::fs::create_dir_all(&late_sessions).unwrap();
    std::fs::write(late_sessions.join("late.json"), br#"{"id":"late"}"#).unwrap();
    let hub_home = prepare_hub_home_from(&state, Vendor::Dsh, None).unwrap();
    assert!(!hub_home.join("sessions").join("late.json").exists());
}

#[test]
fn hub_home_migration_runs_once_per_vendor() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let user_src = dir.path().join("user-dsh");
    let iso_dsh = state.join("isolated-homes").join("dsh");
    let iso_sessions = iso_dsh.join("sessions");
    let iso_cache = iso_dsh.join("llm-deepseek");
    std::fs::create_dir_all(&user_src).unwrap();
    std::fs::create_dir_all(&iso_sessions).unwrap();
    std::fs::create_dir_all(&iso_cache).unwrap();

    std::fs::write(iso_sessions.join("initial.json"), br#"{"id":"initial"}"#).unwrap();
    std::fs::write(iso_cache.join("initial.bin"), b"initial-cache").unwrap();

    let hub_home = prepare_hub_home_from(&state, Vendor::Dsh, Some(&user_src)).unwrap();
    let marker = hub_home.join(".migrated-from-isolated");
    assert!(
        marker.is_file(),
        "migration marker should exist after first run"
    );
    assert!(hub_home.join("sessions").join("initial.json").is_file());
    assert!(hub_home.join("llm-deepseek").join("initial.bin").is_file());

    // Simulate a Worker writing new files into its isolated home after Hub migration.
    std::fs::write(iso_sessions.join("worker-only.json"), br#"{"id":"worker"}"#).unwrap();
    std::fs::write(iso_cache.join("worker-only.bin"), b"worker-cache").unwrap();

    let hub_home_again = prepare_hub_home_from(&state, Vendor::Dsh, Some(&user_src)).unwrap();
    assert_eq!(hub_home_again, hub_home);
    assert!(marker.is_file());
    assert!(
        !hub_home.join("sessions").join("worker-only.json").exists(),
        "new worker session file must not be copied after migration marker exists"
    );
    assert!(
        !hub_home
            .join("llm-deepseek")
            .join("worker-only.bin")
            .exists(),
        "new worker cache file must not be copied after migration marker exists"
    );
}

#[cfg(unix)]
#[test]
fn hub_dsh_turn_requires_and_starts_from_migrated_session_state() {
    use polyclave_adapters::{base_environment, prepare_hub_home_without_migration_for_test};
    use polyclave_os::{spawn_supervised, write_private_file, SpawnSpec};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let scratch = state.join("hub-read-only");
    let tmp = state.join("tmp");
    let user_src = root.join("user-dsh");
    let iso_sessions = state.join("isolated-homes").join("dsh").join("sessions");
    for path in [&scratch, &tmp, &user_src, &iso_sessions] {
        std::fs::create_dir_all(path).unwrap();
    }
    std::fs::write(user_src.join(".credentials.yaml"), "token: test\n").unwrap();

    let session_id = "session-202900f8-test";
    let session_bytes = br#"{"id":"session-202900f8-test","messages":[]}"#;
    std::fs::write(
        iso_sessions.join(format!("{session_id}.json")),
        session_bytes,
    )
    .unwrap();

    let supervisor = root.join("fake-supervisor");
    std::fs::write(
        &supervisor,
        r#"#!/usr/bin/env python3
import ctypes, os, struct, subprocess, sys

assert sys.argv[1] == "--supervisor-exec", sys.argv
marker, worker, *worker_args = sys.argv[2:]
pid = os.getpid()
if sys.platform == "darwin":
    libc = ctypes.CDLL("libc.dylib")
    buf = ctypes.create_string_buffer(136)
    assert libc.proc_pidinfo(pid, 3, 0, buf, 136) == 136
    sec, usec = struct.unpack_from("<QQ", buf.raw, 120)
    started_at = f"{sec}.{usec:06d}"
else:
    with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as fh:
        tail = fh.read().rsplit(")", 1)[1].split()
    started_at = tail[19]

sys.stdout.write(f"ready\t{started_at}\n")
sys.stdout.flush()

go_line = sys.stdin.buffer.readline()
if go_line != b"go\n":
    sys.exit(125)
length = int(sys.stdin.buffer.readline().strip())
prompt = sys.stdin.buffer.read(length)
with open(marker, "wb") as fh:
    fh.write(b"released\n")

proc = subprocess.run([worker, *worker_args], input=prompt)
sys.exit(proc.returncode)
"#,
    )
    .unwrap();
    std::fs::set_permissions(&supervisor, std::fs::Permissions::from_mode(0o700)).unwrap();

    let fake_dsh = root.join("fake-dsh");
    std::fs::write(
        &fake_dsh,
        r#"#!/usr/bin/env python3
import json, os, sys

argv = sys.argv[1:]
assert "--session-id" in argv, argv
session_id = argv[argv.index("--session-id") + 1]
dsh_home = os.environ["DSH_HOME"]
session_file = os.path.join(dsh_home, "sessions", f"{session_id}.json")
if not os.path.isfile(session_file):
    sys.stderr.write(f'session "{session_id}" does not exist\n')
    sys.exit(1)

_prompt = sys.stdin.read()
for ev in (
    {"type": "session", "sessionId": session_id},
    {"type": "text", "text": "resumed from migrated hub session"},
    {"type": "final", "reason": {"kind": "completed"}},
):
    print(json.dumps(ev), flush=True)
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();

    let run_hub_turn = |turn_id: i64, hub_home: &Path| -> (i32, String, String) {
        let patch_path = tmp.join(format!("dsh-patch-turn-{turn_id}.yml"));
        let yaml =
            render_dsh_patch_yaml(Some(("http://127.0.0.1:4310/mcp", "hub-turn-token")), None)
                .unwrap();
        write_private_file(&patch_path, yaml.as_bytes()).unwrap();
        let args = dsh_args_with_patches(&[&patch_path], &[], Some(session_id));
        let mut env = base_environment();
        env.push(("DSH_HOME".into(), hub_home.as_os_str().to_owned()));
        env.push(("DSH_PERMISSION_MODE".into(), "read-only".into()));
        let marker = tmp.join(format!("turn-{turn_id}.released"));
        let mut child = spawn_supervised(&SpawnSpec {
            supervisor: supervisor.clone(),
            worker: fake_dsh.clone(),
            args,
            cwd: scratch.clone(),
            env,
            released: marker,
        })
        .unwrap();
        let mut stdout = child.take_stdout().unwrap();
        let mut stderr = child.take_stderr().unwrap();
        child.go(b"continue").unwrap();
        let mut out = String::new();
        stdout.read_to_string(&mut out).unwrap();
        let mut err = String::new();
        stderr.read_to_string(&mut err).unwrap();
        let code = child.wait().unwrap();
        (code, out, err)
    };

    // Shape 1 (regression): with migration disabled, the session exists only in
    // isolated-homes/dsh/sessions, so the Hub turn fails with "does not exist".
    let unmigrated_home =
        prepare_hub_home_without_migration_for_test(&state, Vendor::Dsh, Some(&user_src)).unwrap();
    assert!(!unmigrated_home
        .join("sessions")
        .join(format!("{session_id}.json"))
        .exists());
    let (code, _out, err) = run_hub_turn(1, &unmigrated_home);
    assert_ne!(code, 0, "unmigrated hub turn must fail");
    assert!(
        err.contains(&format!("session \"{session_id}\" does not exist")),
        "unexpected stderr: {err:?}"
    );

    // Shape 2: with migration enabled, prepare_hub_home_from copies the session
    // into hub-homes/dsh/sessions and the Hub turn completes.
    let migrated_home = prepare_hub_home_from(&state, Vendor::Dsh, Some(&user_src)).unwrap();
    let migrated_session = migrated_home
        .join("sessions")
        .join(format!("{session_id}.json"));
    assert_eq!(std::fs::read(&migrated_session).unwrap(), session_bytes);

    let (code, out, err) = run_hub_turn(2, &migrated_home);
    assert_eq!(code, 0, "migrated hub turn failed: {err:?}");
    assert!(err.is_empty(), "unexpected stderr: {err:?}");
    let events: Vec<_> = out.lines().filter_map(parse_dsh).collect();
    assert_eq!(
        events,
        vec![
            AgentEvent::Session {
                id: session_id.into(),
            },
            AgentEvent::TextDelta {
                text: "resumed from migrated hub session".into(),
            },
            AgentEvent::Finished { success: true },
        ]
    );
}
/// Claude's real encoding: every character that is not `[A-Za-z0-9]` becomes `-`, so a
/// drive-letter work path becomes dashes and names. Mapping only separators and dots (an
/// earlier version of this helper) left the question mark and the drive colon in the name
/// on Windows; NTFS reads a colon as the start of an alternate data stream, so two fixture
/// directories collapsed into one and the "worker project is absent" assertion failed for a
/// reason that does not exist in production.
fn encode_claude_project_dir(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

#[test]
fn hub_home_migration_copies_only_hub_claude_project_and_skips_worker_projects() {
    use polyclave_adapters::prepare_hub_home_from_for_threads;

    let dir = tempfile::tempdir().unwrap();
    let state = polyclave_os::canonical_real_path(&dir.path().join("state")).unwrap_or_else(|_| {
        std::fs::create_dir_all(dir.path().join("state")).unwrap();
        polyclave_os::canonical_real_path(&dir.path().join("state")).unwrap()
    });
    let hub_cwd = state.join("hub-read-only");
    let worker_cwd = state.join("worker-repo");
    std::fs::create_dir_all(&hub_cwd).unwrap();
    std::fs::create_dir_all(&worker_cwd).unwrap();

    let encoded_hub = encode_claude_project_dir(&hub_cwd);
    let encoded_worker = encode_claude_project_dir(&worker_cwd);
    let iso_projects = state.join("isolated-homes").join("claude").join("projects");
    let hub_project_dir = iso_projects.join(&encoded_hub);
    let worker_project_dir = iso_projects.join(&encoded_worker);
    std::fs::create_dir_all(&hub_project_dir).unwrap();
    std::fs::create_dir_all(&worker_project_dir).unwrap();

    let hub_bytes = br#"{"type":"user","message":"hub"}"#;
    let worker_bytes = br#"{"type":"user","message":"worker-only"}"#;
    std::fs::write(hub_project_dir.join("hub-thread-1.jsonl"), hub_bytes).unwrap();
    std::fs::write(
        worker_project_dir.join("worker-thread-1.jsonl"),
        worker_bytes,
    )
    .unwrap();

    let hub_home = prepare_hub_home_from_for_threads(&state, Vendor::Claude, None, &[]).unwrap();
    assert_eq!(
        std::fs::read(
            hub_home
                .join("projects")
                .join(&encoded_hub)
                .join("hub-thread-1.jsonl")
        )
        .unwrap(),
        hub_bytes
    );
    // Assert on the listing, not on an absent path: on every OS this says the Hub home holds
    // exactly the Hub's own project.
    let mut copied: Vec<String> = std::fs::read_dir(hub_home.join("projects"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    copied.sort();
    assert_eq!(
        copied,
        vec![encoded_hub.clone()],
        "hub-homes/claude/projects must hold only the hub's project, got {copied:?}"
    );
    assert!(hub_home.join(".migrated-from-isolated").is_file());

    // When no Hub cwd project exists, nothing is copied and the marker is still written.
    let dir_empty = tempfile::tempdir().unwrap();
    let state_empty = dir_empty.path().join("state");
    let worker_only_dir = state_empty
        .join("isolated-homes")
        .join("claude")
        .join("projects")
        .join("worker-only-cwd");
    std::fs::create_dir_all(&worker_only_dir).unwrap();
    std::fs::write(worker_only_dir.join("w.jsonl"), worker_bytes).unwrap();
    let empty_hub_home =
        prepare_hub_home_from_for_threads(&state_empty, Vendor::Claude, None, &[]).unwrap();
    assert!(!empty_hub_home
        .join("projects")
        .join("worker-only-cwd")
        .exists());
    assert!(empty_hub_home.join(".migrated-from-isolated").is_file());
}

#[test]
fn hub_home_migration_copies_only_hub_codex_and_agy_threads_and_skips_worker_history() {
    use polyclave_adapters::prepare_hub_home_from_for_threads;

    // Codex: copy only transcripts matching hub_provider_threads ids.
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let iso_codex = state.join("isolated-homes").join("codex");
    let codex_day = iso_codex
        .join("sessions")
        .join("2026")
        .join("12")
        .join("06");
    let codex_arch = iso_codex.join("archived_sessions");
    std::fs::create_dir_all(&codex_day).unwrap();
    std::fs::create_dir_all(&codex_arch).unwrap();

    let hub_codex_1 = br#"{"thread_id":"hub-t1"}"#;
    let hub_codex_2 = br#"{"thread_id":"hub-t2"}"#;
    let worker_codex = br#"{"thread_id":"worker-t1"}"#;
    let worker_codex_prefix = br#"{"thread_id":"hub-t10"}"#;
    std::fs::write(
        codex_day.join("rollout-2026-12-06T10-00-00-hub-t1.jsonl"),
        hub_codex_1,
    )
    .unwrap();
    std::fs::write(
        codex_day.join("rollout-2026-12-06T10-00-00-worker-t1.jsonl"),
        worker_codex,
    )
    .unwrap();
    std::fs::write(
        codex_day.join("rollout-2026-12-06T10-00-00-hub-t10.jsonl"),
        worker_codex_prefix,
    )
    .unwrap();
    std::fs::write(
        codex_arch.join("rollout-2026-12-05T10-00-00-hub-t2.jsonl"),
        hub_codex_2,
    )
    .unwrap();
    std::fs::write(
        codex_arch.join("rollout-2026-12-05T10-00-00-worker-arch.jsonl"),
        worker_codex,
    )
    .unwrap();

    let codex_hub = prepare_hub_home_from_for_threads(
        &state,
        Vendor::Codex,
        None,
        &["hub-t1".into(), "hub-t2".into()],
    )
    .unwrap();
    assert_eq!(
        std::fs::read(
            codex_hub
                .join("sessions")
                .join("2026")
                .join("12")
                .join("06")
                .join("rollout-2026-12-06T10-00-00-hub-t1.jsonl")
        )
        .unwrap(),
        hub_codex_1
    );
    assert_eq!(
        std::fs::read(
            codex_hub
                .join("archived_sessions")
                .join("rollout-2026-12-05T10-00-00-hub-t2.jsonl")
        )
        .unwrap(),
        hub_codex_2
    );
    assert!(!codex_hub
        .join("sessions")
        .join("2026")
        .join("12")
        .join("06")
        .join("rollout-2026-12-06T10-00-00-worker-t1.jsonl")
        .exists());
    assert!(!codex_hub
        .join("sessions")
        .join("2026")
        .join("12")
        .join("06")
        .join("rollout-2026-12-06T10-00-00-hub-t10.jsonl")
        .exists());
    assert!(!codex_hub
        .join("archived_sessions")
        .join("rollout-2026-12-05T10-00-00-worker-arch.jsonl")
        .exists());
    assert!(codex_hub.join(".migrated-from-isolated").is_file());

    // Agy: copy only conversation & brain entries matching hub_provider_threads ids.
    let iso_agy = state
        .join("isolated-homes")
        .join("agy")
        .join("antigravity-cli");
    std::fs::create_dir_all(iso_agy.join("conversations")).unwrap();
    std::fs::create_dir_all(
        iso_agy
            .join("brain")
            .join("agy-hub-1")
            .join(".system_generated/logs"),
    )
    .unwrap();
    std::fs::create_dir_all(
        iso_agy
            .join("brain")
            .join("agy-worker-1")
            .join(".system_generated/logs"),
    )
    .unwrap();
    std::fs::create_dir_all(iso_agy.join("code_tracker")).unwrap();

    let agy_pb = b"hub-pb-bytes";
    let agy_transcript = br#"{"event":"init"}"#;
    std::fs::write(iso_agy.join("conversations").join("agy-hub-1.pb"), agy_pb).unwrap();
    std::fs::write(
        iso_agy.join("conversations").join("agy-worker-1.pb"),
        b"worker-pb",
    )
    .unwrap();
    std::fs::write(
        iso_agy
            .join("brain")
            .join("agy-hub-1")
            .join(".system_generated/logs/transcript.jsonl"),
        agy_transcript,
    )
    .unwrap();
    std::fs::write(
        iso_agy
            .join("brain")
            .join("agy-worker-1")
            .join(".system_generated/logs/transcript.jsonl"),
        b"worker-transcript",
    )
    .unwrap();
    std::fs::write(iso_agy.join("code_tracker").join("huge.bin"), b"0123456789").unwrap();

    let agy_hub =
        prepare_hub_home_from_for_threads(&state, Vendor::Agy, None, &["agy-hub-1".into()])
            .unwrap();
    let dst_agy = agy_hub.join("antigravity-cli");
    assert_eq!(
        std::fs::read(dst_agy.join("conversations").join("agy-hub-1.pb")).unwrap(),
        agy_pb
    );
    assert_eq!(
        std::fs::read(
            dst_agy
                .join("brain")
                .join("agy-hub-1")
                .join(".system_generated/logs/transcript.jsonl")
        )
        .unwrap(),
        agy_transcript
    );
    assert!(!dst_agy
        .join("conversations")
        .join("agy-worker-1.pb")
        .exists());
    assert!(!dst_agy.join("brain").join("agy-worker-1").exists());
    assert!(!dst_agy.join("code_tracker").exists());
    assert!(agy_hub.join(".migrated-from-isolated").is_file());

    // Vendor with no Hub thread copies nothing and still writes the marker.
    let empty_dir = tempfile::tempdir().unwrap();
    let empty_state = empty_dir.path().join("state");
    let empty_codex = empty_state
        .join("isolated-homes")
        .join("codex")
        .join("sessions");
    std::fs::create_dir_all(&empty_codex).unwrap();
    std::fs::write(empty_codex.join("rollout-worker-only.jsonl"), b"worker").unwrap();
    let empty_hub =
        prepare_hub_home_from_for_threads(&empty_state, Vendor::Codex, None, &[]).unwrap();
    assert!(!empty_hub
        .join("sessions")
        .join("rollout-worker-only.jsonl")
        .exists());
    assert!(empty_hub.join(".migrated-from-isolated").is_file());
}

#[test]
fn hub_home_migration_for_dsh_skips_worker_cwd_sessions_and_keeps_hub_cwd_sessions() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("state")).unwrap();
    let state = polyclave_os::canonical_real_path(&dir.path().join("state")).unwrap();
    let hub_cwd = state.join("hub-read-only");
    std::fs::create_dir_all(&hub_cwd).unwrap();

    let iso_sessions = state.join("isolated-homes").join("dsh").join("sessions");
    std::fs::create_dir_all(&iso_sessions).unwrap();

    let hub_json = serde_json::json!({
        "id": "hub-s1",
        "cwd": hub_cwd.to_string_lossy(),
        "messages": []
    })
    .to_string();
    let worker_json = serde_json::json!({
        "id": "worker-s1",
        "cwd": "/tmp/some-worker-repo",
        "messages": []
    })
    .to_string();
    std::fs::write(iso_sessions.join("hub-s1.json"), hub_json.as_bytes()).unwrap();
    std::fs::write(iso_sessions.join("worker-s1.json"), worker_json.as_bytes()).unwrap();

    let hub_home = prepare_hub_home_from(&state, Vendor::Dsh, None).unwrap();
    assert_eq!(
        std::fs::read(hub_home.join("sessions").join("hub-s1.json")).unwrap(),
        hub_json.as_bytes()
    );
    assert!(
        !hub_home.join("sessions").join("worker-s1.json").exists(),
        "worker-cwd dsh session must be absent from hub-homes/dsh"
    );
    assert!(hub_home.join(".migrated-from-isolated").is_file());
}

#[cfg(target_os = "macos")]
#[test]
fn worker_seatbelt_profile_text_remains_unchanged_after_shared_builder() {
    use polyclave_adapters::{MacosSeatbeltIsolation, WorkerIsolation};
    use polyclave_proto::Vendor;
    use std::os::unix::fs::MetadataExt;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = state.join("worktrees/r1-a1");
    let staging = state.join("staging/r1-a1.git");
    let scratch = state.join("tmp/turn-1");
    let fake_home = root.join("fake-home");
    for d in [&state, &work, &staging, &scratch, &fake_home] {
        std::fs::create_dir_all(d).unwrap();
    }
    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(fake_home.clone())
        .with_dsh_home(fake_home.join(".dsh"));

    let simple = iso.build_profile(std::slice::from_ref(&work)).unwrap();
    assert!(simple.contains("(allow network-bind (local ip \"localhost:*\"))"));
    assert!(simple.contains("(allow network-inbound (local ip \"localhost:*\"))"));
    assert!(simple.contains("(allow network-outbound"));
    assert!(!simple.contains(&format!(
        "(deny file-read* (subpath \"{}\"))",
        fake_home.display()
    )));

    let config = state.join("tmp/mcp-turn-1.json");
    let mcp_url = "http://127.0.0.1:4310/mcp";
    let (start_p, end_p) = polyclave_adapters::dev_port_range_for_worktree(&work);
    let mut expected_ports = String::from(" (remote tcp \"localhost:4310\")");
    for p in start_p..=end_p {
        expected_ports.push_str(&format!(" (remote tcp \"localhost:{p}\")"));
    }

    let turn = Uuid::nil();
    let turn_home = state.join("tmp/worker-1").join(turn.to_string());
    std::fs::create_dir_all(&turn_home).unwrap();
    let (_, claude_args) = iso
        .verified_worker_command_for(
            Vendor::Claude,
            Path::new("/usr/bin/true"),
            &[],
            &[work.clone(), staging.clone(), turn_home.clone()],
            Some(&config),
            mcp_url,
        )
        .unwrap();
    let claude_profile = claude_args[1].to_str().unwrap();
    let uid = std::fs::metadata(&state).unwrap().uid();
    let claude_iso_home = state.join("isolated-homes/claude");
    let claude_tmp = state
        .join("staging/r1-a1.git/polyclave-tmp")
        .join(turn.to_string());
    let project = claude_iso_home
        .join("projects")
        .join(encode_claude_project_dir(&work));
    let claude_uid_tmp = PathBuf::from(format!("/private/tmp/claude-{uid}"));
    let expected_claude = format!(
        "(version 1)\n\
         (deny default)\n\
         (allow process*)\n\
         (allow sysctl-read)\n\
         (allow mach-lookup)\n\
         (deny mach-lookup (global-name \"com.apple.pasteboard.1\"))\n\
         (allow ipc-posix*)\n\
         (allow signal (target same-sandbox))\n\
         (allow file-read*)\n\
         (deny file-read* (require-all (subpath \"{state}\")\n\
              (require-not (require-any (subpath \"{work}\") (subpath \"{claude_tmp}\") (subpath \"{turn_home}\") (subpath \"{project}\") (subpath \"{claude_iso_home}/skills\") (literal \"{config}\")))))\n\
         (allow file-read-metadata (literal \"{state}\") (literal \"{state}/worktrees\") (literal \"{state}/staging\") (literal \"{staging}\") (literal \"{staging}/polyclave-tmp\") (literal \"{state}/tmp\") (literal \"{state}/tmp/worker-1\") (literal \"{state}/isolated-homes\") (literal \"{claude_iso_home}\") (literal \"{claude_iso_home}/projects\"))\n\
         (deny file-read* (require-all (subpath \"{home}/.claude\") (require-not (require-any (literal \"{home}/.claude/.credentials.json\") (subpath \"{home}/.claude/skills\")))))\n\
         (allow file-read-metadata (literal \"{home}/.claude\"))\n\
         (deny file-read* (literal \"{home}/.cargo/credentials\") (literal \"{home}/.cargo/credentials.toml\"))\n\
         (deny file-read* (subpath \"/Library/Keychains\") (subpath \"/System/Library/Keychains\") (subpath \"{home}/.codex\") (subpath \"{home}/.gemini\") (subpath \"{home}/.dsh\") (subpath \"{home}/Library/Keychains\") (subpath \"{home}/.minimax\") (subpath \"{home}/.ssh\") (subpath \"{home}/.config/gh\") (subpath \"{home}/.aws\") (subpath \"{home}/.gnupg\") (subpath \"{home}/.kube\") (subpath \"{home}/.config/gcloud\") (subpath \"{home}/.config/op\") (subpath \"{home}/Library/Group Containers\") (subpath \"{home}/.zsh_sessions\") (subpath \"{home}/Library/Safari\") (subpath \"{home}/Library/Application Support/Google/Chrome\") (subpath \"{home}/Library/Application Support/Chromium\") (subpath \"{home}/Library/Application Support/Microsoft Edge\") (subpath \"{home}/Library/Application Support/BraveSoftware/Brave-Browser\") (subpath \"{home}/Library/Application Support/Arc\") (subpath \"{home}/Library/Application Support/Firefox\") (subpath \"{home}/Library/Cookies\") (subpath \"{home}/Library/Mail\") (subpath \"{home}/Library/Messages\") (literal \"{home}/.claude.json\") (literal \"{home}/.netrc\") (literal \"{home}/.docker/config.json\") (literal \"{home}/.config/git/credentials\") (literal \"{home}/.pypirc\") (literal \"{home}/.git-credentials\") (literal \"{home}/.zsh_history\") (literal \"{home}/.bash_history\"))\n\
         (allow network-bind (local ip \"localhost:*\"))\n\
         (allow network-inbound (local ip \"localhost:*\"))\n\
         (allow system-socket (socket-domain AF_SYSTEM) (socket-protocol 2))\n\
         (deny file-read* (regex #\"^/dev/ttys[0-9]+$\"))\n\
         (allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") (subpath \"{work}\") (subpath \"{claude_tmp}\") (subpath \"{turn_home}\") (subpath \"{project}\"))\n\
         (allow network-outbound{expected_ports}\n\
              (remote unix-socket (path-literal \"/private/var/run/mDNSResponder\"))\n\
              (require-all (remote tcp \"*:80\") (require-not (remote ip \"localhost:*\")))\n\
              (require-all (remote tcp \"*:443\") (require-not (remote ip \"localhost:*\")))\n\
              (require-all (remote udp \"*:53\") (require-not (remote ip \"localhost:*\"))))\n\
         (deny file-read* file-write* (subpath \"{claude_uid_tmp}\"))\n\
         (deny file-write* (subpath \"{work}/.git\"))",
        state = state.display(),
        claude_iso_home = claude_iso_home.display(),
        work = work.display(),
        claude_tmp = claude_tmp.display(),
        turn_home = turn_home.display(),
        project = project.display(),
        claude_uid_tmp = claude_uid_tmp.display(),
        config = config.display(),
        staging = staging.display(),
        home = fake_home.display(),
    );
    assert_eq!(claude_profile, expected_claude);

    for (vendor, expect_pty) in [
        (Vendor::Codex, false),
        (Vendor::Agy, true),
        (Vendor::Dsh, true),
    ] {
        let (_, args) = iso
            .verified_worker_command_for(
                vendor,
                Path::new("/usr/bin/true"),
                &[],
                &[work.clone(), staging.clone(), scratch.clone()],
                None,
                mcp_url,
            )
            .unwrap();
        let profile = args[1].to_str().unwrap();
        assert_eq!(profile.contains("(allow pseudo-tty)"), expect_pty);
        assert!(profile.contains("(allow network-bind (local ip \"localhost:*\"))"));
        assert!(profile.contains("(allow network-outbound"));
        assert!(profile.contains(&format!(
            "(deny file-write* (subpath \"{}/.git\"))",
            work.display()
        )));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn host_check_seatbelt_profile_denies_network_real_home_credentials_and_state_dir() {
    use polyclave_adapters::{HostCheckSandboxPaths, MacosSeatbeltIsolation};

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let fake_home = root.join("fake-home");
    let cargo_home = fake_home.join(".cargo");
    let rustup_home = fake_home.join(".rustup");
    let nvm_dir = fake_home.join(".nvm");
    let worktree = root.join("review-wt");
    let cargo_target_dir = state.join("cache/cargo-target/proj-abc");
    let scratch_home = root.join("check-scratch/home");
    let scratch_tmpdir = root.join("check-scratch/tmp");
    let mirror_path = state.join("mirrors/repo.git");
    let node_modules = root.join("checkout/apps/polyclave-app/ui/node_modules");
    for d in [
        &state,
        &fake_home,
        &cargo_home,
        &rustup_home,
        &nvm_dir,
        &worktree,
        &cargo_target_dir,
        &scratch_home,
        &scratch_tmpdir,
        &mirror_path,
        &node_modules,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }

    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(fake_home.clone());
    let profile = iso
        .build_host_check_profile(&HostCheckSandboxPaths {
            worktree: worktree.clone(),
            cargo_target_dir: Some(cargo_target_dir.clone()),
            scratch_home: scratch_home.clone(),
            scratch_tmpdir: scratch_tmpdir.clone(),
            read_only_paths: vec![
                cargo_home.clone(),
                rustup_home.clone(),
                nvm_dir.clone(),
                mirror_path.clone(),
                node_modules.clone(),
            ],
            denied_read_paths: vec![
                cargo_home.join("credentials"),
                cargo_home.join("credentials.toml"),
            ],
        })
        .unwrap();

    // No network rules allowed at all (outbound, inbound, bind, loopback all denied by default).
    assert!(profile.contains("(deny default)"));
    assert!(!profile.contains("(allow network-"));

    // State dir denied except check cache and mirror_path.
    assert!(profile.contains(&format!(
        "(deny file-read* (require-all (subpath \"{}\")",
        state.display()
    )));
    assert!(profile.contains(&format!("(subpath \"{}\")", cargo_target_dir.display())));
    assert!(profile.contains(&format!("(subpath \"{}\")", mirror_path.display())));
    assert!(!profile.contains("isolated-homes"));

    // Real home denied except read-only toolchains.
    assert!(profile.contains(&format!(
        "(deny file-read* (require-all (subpath \"{}\")",
        fake_home.display()
    )));
    assert!(profile.contains(&format!("(subpath \"{}\")", cargo_home.display())));
    assert!(profile.contains(&format!("(subpath \"{}\")", rustup_home.display())));
    assert!(profile.contains(&format!("(subpath \"{}\")", nvm_dir.display())));

    // Explicit credential store denials (including all 4 vendors + system keychains + cargo credentials).
    for expected in [
        "(subpath \"/Library/Keychains\")",
        "(subpath \"/System/Library/Keychains\")",
        &format!("(subpath \"{}\")", fake_home.join(".ssh").display()),
        &format!("(subpath \"{}\")", fake_home.join(".config/gh").display()),
        &format!(
            "(literal \"{}\")",
            fake_home.join(".git-credentials").display()
        ),
        &format!("(literal \"{}\")", fake_home.join(".netrc").display()),
        &format!(
            "(subpath \"{}\")",
            fake_home.join("Library/Keychains").display()
        ),
        &format!("(subpath \"{}\")", fake_home.join(".claude").display()),
        &format!("(subpath \"{}\")", fake_home.join(".codex").display()),
        &format!("(subpath \"{}\")", fake_home.join(".gemini").display()),
        &format!("(subpath \"{}\")", fake_home.join(".dsh").display()),
        &format!("(subpath \"{}\")", cargo_home.join("credentials").display()),
        &format!(
            "(subpath \"{}\")",
            cargo_home.join("credentials.toml").display()
        ),
    ] {
        assert!(
            profile.contains(expected),
            "missing denial {expected}:\n{profile}"
        );
    }

    // Write rule contains ONLY /dev/null, /dev/tty, worktree, scratch_home, scratch_tmpdir, cargo_target_dir.
    let write_line = profile
        .lines()
        .find(|line| line.starts_with("(allow file-write*"))
        .expect("allow file-write* line missing");
    assert_eq!(
        write_line,
        format!(
            "(allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") (subpath \"{}\") (subpath \"{}\") (subpath \"{}\") (subpath \"{}\"))",
            worktree.display(),
            scratch_home.display(),
            scratch_tmpdir.display(),
            cargo_target_dir.display(),
        )
    );
    assert!(!write_line.contains(&cargo_home.display().to_string()));
    assert!(!write_line.contains(&rustup_home.display().to_string()));
    assert!(!write_line.contains(&nvm_dir.display().to_string()));
    assert!(!write_line.contains(&mirror_path.display().to_string()));
    assert!(!write_line.contains(&node_modules.display().to_string()));
    assert!(profile.contains(&format!(
        "(deny file-write* (subpath \"{}\"))",
        worktree.join(".git").display()
    )));

    // Empty home_read_exceptions produces a valid direct subpath denial without empty (require-any ).
    let bare_home = root.join("bare-home");
    std::fs::create_dir_all(&bare_home).unwrap();
    let bare_iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(bare_home.clone());
    let bare_profile = bare_iso
        .build_host_check_profile(&HostCheckSandboxPaths {
            worktree,
            cargo_target_dir: None,
            scratch_home,
            scratch_tmpdir,
            read_only_paths: Vec::new(),
            denied_read_paths: Vec::new(),
        })
        .unwrap();
    assert!(bare_profile.contains(&format!(
        "(deny file-read* (subpath \"{}\"))",
        bare_home.display()
    )));
    assert!(!bare_profile.contains("(require-any )"));
}

#[test]
fn mcode_vendor_capabilities_match_reviewer_contract() {
    let cap = vendor_capabilities(Vendor::Mcode);
    assert_eq!(cap.vendor, Vendor::Mcode);
    assert_eq!(cap.cli_name, "mcode");
    assert_eq!(cap.hub_provider_kind, "mcode_cli");
    assert!(cap.uses_host_staging);
    assert_eq!(cap.mcp_injection, McpInjection::AcpBridge);
    assert!(cap.supports_reasoning_effort);
    assert!(cap.requires_external_isolation);
}

#[cfg(target_os = "macos")]
#[test]
fn mcode_reviewer_seatbelt_profile_keeps_worktree_read_only_and_data_dir_writable() {
    use polyclave_adapters::{
        mcode_acp_reviewer, mcode_data_dir, mcode_reviewer_data_dir, MacosSeatbeltIsolation,
    };

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let staging = root.join("staging");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_home = root.join("fake-home");
    for d in [&state, &worktree, &staging, &primary, &mirror, &fake_home] {
        std::fs::create_dir_all(d).unwrap();
    }

    let worker_dir = mcode_data_dir(&state).unwrap();
    let data_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");
    let fake_bridge = Path::new("/usr/bin/true");
    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home.clone());

    let ctx = WorkerContext {
        executable: &fake_mcode,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        turn_id: 1,
        mcp_url: "http://127.0.0.1:4310/mcp",
        token: "tok",
        model: Some("MiniMax-M4"),
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let cmd = mcode_acp_reviewer(&ctx, fake_bridge, Some(&iso)).unwrap();
    assert_eq!(cmd.executable, Path::new("/usr/bin/sandbox-exec"));
    let profile = cmd.args[1].to_str().unwrap();

    let write_line = profile
        .lines()
        .find(|line| line.starts_with("(allow file-write*"))
        .expect("allow file-write* rule");
    assert!(
        write_line.contains(&format!("(subpath \"{}\")", data_dir.display())),
        "reviewer data_dir must be writable: {write_line}"
    );
    assert!(
        !write_line.contains(&format!("(subpath \"{}\")", worker_dir.display())),
        "worker data_dir must NOT be writable for mcode Reviewer: {write_line}"
    );
    assert!(
        !write_line.contains(&format!("(subpath \"{}\")", worktree.display())),
        "worktree must NOT be writable for mcode Reviewer: {write_line}"
    );
    assert!(
        profile.contains(&format!(
            "(subpath \"{}\")",
            fake_home.join(".minimax").display()
        )),
        "real ~/.minimax must be in sensitive_reads denial: {profile}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn mcode_reviewer_seatbelt_allows_data_dir_writes_and_blocks_worktree_writes() {
    use polyclave_adapters::{mcode_acp_reviewer, mcode_reviewer_data_dir, MacosSeatbeltIsolation};
    use std::process::Command;

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let staging = root.join("staging");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_home = root.join("fake-home");
    let fake_minimax = fake_home.join(".minimax");
    for d in [
        &state,
        &worktree,
        &staging,
        &primary,
        &mirror,
        &fake_minimax,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(worktree.join("README.md"), b"hello").unwrap();
    std::fs::write(fake_minimax.join("secret.json"), b"secret").unwrap();

    let data_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");
    let fake_bridge = Path::new("/usr/bin/true");
    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home);

    let ctx = WorkerContext {
        executable: &fake_mcode,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        turn_id: 1,
        mcp_url: "http://127.0.0.1:4310/mcp",
        token: "tok",
        model: Some("MiniMax-M4"),
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let cmd = mcode_acp_reviewer(&ctx, fake_bridge, Some(&iso)).unwrap();
    assert_eq!(cmd.executable, Path::new("/usr/bin/sandbox-exec"));
    let profile = cmd.args[1].to_str().unwrap();

    // 1. Writing in data_dir succeeds; 2. Reading worktree succeeds;
    // 3. Writing in worktree fails; 4. Reading ~/.minimax fails.
    let script = r#"
set -e
echo ok > "$1/probe.txt"
cat "$2/README.md" >/dev/null
if (echo bad > "$2/evil.txt") 2>/dev/null; then
  echo "worktree write unexpectedly succeeded" >&2
  exit 1
fi
if (cat "$3/secret.json") >/dev/null 2>&1; then
  echo "real .minimax read unexpectedly succeeded" >&2
  exit 1
fi
"#;
    let out = Command::new(&cmd.executable)
        .args(["-p", profile, "/bin/sh", "-c", script, "sh"])
        .arg(&data_dir)
        .arg(&worktree)
        .arg(&fake_minimax)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "sandbox-exec probe failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(data_dir.join("probe.txt").is_file());
    assert!(!worktree.join("evil.txt").exists());
}

#[test]
fn mcode_active_dir_follows_install_json_and_ignores_foreign_prefixes() {
    use polyclave_adapters::mcode_active_dir;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");

    // npm-prefix install: the prefix is the install root above bin/.
    let inst = root.join("inst");
    std::fs::create_dir_all(inst.join("bin")).unwrap();
    std::fs::copy(&fixture, inst.join("bin/mcode")).unwrap();
    std::fs::write(
        inst.join("install.json"),
        serde_json::json!({
            "updateOwner": "npm-prefix",
            "prefix": inst.to_string_lossy().into_owned(),
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        mcode_active_dir(&inst.join("bin/mcode")),
        Some(inst.join(".mcode-active"))
    );
    assert!(inst.join(".mcode-active").is_dir());

    // A prefix that is not an ancestor of the launcher is not trusted.
    let foreign = root.join("foreign");
    std::fs::create_dir_all(foreign.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("elsewhere")).unwrap();
    std::fs::copy(&fixture, foreign.join("bin/mcode")).unwrap();
    std::fs::write(
        foreign.join("install.json"),
        serde_json::json!({
            "updateOwner": "npm-prefix",
            "prefix": root.join("elsewhere").to_string_lossy().into_owned(),
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(mcode_active_dir(&foreign.join("bin/mcode")), None);
    assert!(!root.join("elsewhere/.mcode-active").exists());

    // No install.json (a test fixture): nothing extra is writable.
    assert_eq!(mcode_active_dir(&fixture), None);
}

#[cfg(target_os = "macos")]
#[test]
fn mcode_reviewer_seatbelt_allows_only_the_launcher_marker_dir_in_the_install() {
    use polyclave_adapters::{mcode_acp_reviewer, mcode_reviewer_data_dir, MacosSeatbeltIsolation};
    use std::process::Command;

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let staging = root.join("staging");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_home = root.join("fake-home");
    let inst = root.join("inst");
    for d in [
        &state,
        &worktree,
        &staging,
        &primary,
        &mirror,
        &fake_home,
        &inst.join("bin"),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");
    let launcher = inst.join("bin/mcode");
    std::fs::copy(&fixture, &launcher).unwrap();
    std::fs::write(
        inst.join("install.json"),
        format!(
            r#"{{"updateOwner":"npm-prefix","prefix":"{}"}}"#,
            inst.display()
        ),
    )
    .unwrap();
    let data_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home);
    let ctx = WorkerContext {
        executable: &launcher,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        turn_id: 1,
        mcp_url: "http://127.0.0.1:4310/mcp",
        token: "tok",
        model: Some("MiniMax-M4"),
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let cmd = mcode_acp_reviewer(&ctx, Path::new("/usr/bin/true"), Some(&iso)).unwrap();
    let profile = cmd.args[1].to_str().unwrap();
    let active = inst.join(".mcode-active");
    assert!(active.is_dir());

    // The marker write succeeds; the rest of the install and the worktree stay read-only.
    let script = r#"
set -e
echo '{"pid":1}' > "$1/1.json"
if (echo bad > "$2/evil.txt") 2>/dev/null; then
  echo "install root write unexpectedly succeeded" >&2
  exit 1
fi
if (echo bad > "$2/bin/evil") 2>/dev/null; then
  echo "install bin write unexpectedly succeeded" >&2
  exit 1
fi
if (echo bad > "$3/evil.txt") 2>/dev/null; then
  echo "worktree write unexpectedly succeeded" >&2
  exit 1
fi
"#;
    let out = Command::new(&cmd.executable)
        .args(["-p", profile, "/bin/sh", "-c", script, "sh"])
        .arg(&active)
        .arg(&inst)
        .arg(&worktree)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "sandbox-exec probe failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(active.join("1.json").is_file());
    assert!(!inst.join("evil.txt").exists());
    assert!(!inst.join("bin/evil").exists());
    assert!(!worktree.join("evil.txt").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn mcode_worker_seatbelt_profile_makes_worktree_writable_and_keeps_git_and_minimax_denied() {
    use polyclave_adapters::{
        mcode_acp_reviewer, mcode_acp_worker, mcode_data_dir, mcode_reviewer_data_dir,
        MacosSeatbeltIsolation,
    };

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let staging = root.join("staging");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_home = root.join("fake-home");
    for d in [&state, &worktree, &staging, &primary, &mirror, &fake_home] {
        std::fs::create_dir_all(d).unwrap();
    }

    let data_dir = mcode_data_dir(&state).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");
    let fake_bridge = Path::new("/usr/bin/true");
    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home.clone());

    let ctx = WorkerContext {
        executable: &fake_mcode,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        turn_id: 2,
        mcp_url: "http://127.0.0.1:4310/mcp",
        token: "tok",
        model: Some("MiniMax-M4"),
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    let worker_cmd = mcode_acp_worker(&ctx, fake_bridge, Some(&iso)).unwrap();
    assert_eq!(worker_cmd.executable, Path::new("/usr/bin/sandbox-exec"));
    let worker_profile = worker_cmd.args[1].to_str().unwrap();

    let write_line = worker_profile
        .lines()
        .find(|line| line.starts_with("(allow file-write*"))
        .expect("allow file-write* rule");
    assert!(
        write_line.contains(&format!("(subpath \"{}\")", worktree.display())),
        "worktree must be writable for mcode Worker: {write_line}"
    );
    assert!(
        write_line.contains(&format!("(subpath \"{}\")", data_dir.display())),
        "data_dir must be writable for mcode Worker: {write_line}"
    );
    assert!(
        worker_profile.contains(&format!(
            "(deny file-write* (subpath \"{}\"))",
            worktree.join(".git").display()
        )),
        "worktree .git must remain denied for writes: {worker_profile}"
    );
    assert!(
        worker_profile.contains(&format!(
            "(subpath \"{}\")",
            fake_home.join(".minimax").display()
        )),
        "real ~/.minimax must remain in sensitive_reads denial: {worker_profile}"
    );

    // Reviewer profile for the same context still keeps the worktree read-only
    // and uses the separate reviewer data dir instead of the Worker data dir.
    let reviewer_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(reviewer_dir.join("auth")).unwrap();
    std::fs::write(reviewer_dir.join("auth/token.json"), b"{}").unwrap();
    let reviewer_cmd = mcode_acp_reviewer(&ctx, fake_bridge, Some(&iso)).unwrap();
    let reviewer_profile = reviewer_cmd.args[1].to_str().unwrap();
    let reviewer_write_line = reviewer_profile
        .lines()
        .find(|line| line.starts_with("(allow file-write*"))
        .expect("allow file-write* rule");
    assert!(
        !reviewer_write_line.contains(&format!("(subpath \"{}\")", worktree.display())),
        "worktree must remain NOT writable for mcode Reviewer: {reviewer_write_line}"
    );
    assert!(
        reviewer_write_line.contains(&format!("(subpath \"{}\")", reviewer_dir.display())),
        "reviewer data_dir must be writable for mcode Reviewer: {reviewer_write_line}"
    );
    assert!(
        !reviewer_write_line.contains(&format!("(subpath \"{}\")", data_dir.display())),
        "worker data_dir must NOT be writable for mcode Reviewer: {reviewer_write_line}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn mcode_worker_seatbelt_allows_worktree_data_dir_and_active_dir_and_blocks_git_install_and_minimax(
) {
    use polyclave_adapters::{
        mcode_acp_worker, mcode_data_dir, tmp_worker_scratch_dir, MacosSeatbeltIsolation,
    };
    use std::process::Command;

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let staging = root.join("staging");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_home = root.join("fake-home");
    let fake_minimax = fake_home.join(".minimax");
    let inst = root.join("inst");
    for d in [
        &state,
        &worktree,
        &worktree.join(".git"),
        &staging,
        &primary,
        &mirror,
        &fake_minimax,
        &inst.join("bin"),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(fake_minimax.join("secret.json"), b"secret").unwrap();

    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");
    let launcher = inst.join("bin/mcode");
    std::fs::copy(&fixture, &launcher).unwrap();
    std::fs::write(
        inst.join("install.json"),
        format!(
            r#"{{"updateOwner":"npm-prefix","prefix":"{}"}}"#,
            inst.display()
        ),
    )
    .unwrap();
    let data_dir = mcode_data_dir(&state).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home);
    let ctx = WorkerContext {
        executable: &launcher,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        turn_id: 3,
        mcp_url: "http://127.0.0.1:4310/mcp",
        token: "tok",
        model: Some("MiniMax-M4"),
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let cmd = mcode_acp_worker(&ctx, Path::new("/usr/bin/true"), Some(&iso)).unwrap();
    assert_eq!(cmd.executable, Path::new("/usr/bin/sandbox-exec"));
    let profile = cmd.args[1].to_str().unwrap();
    let active = inst.join(".mcode-active");
    assert!(active.is_dir());
    let staging_tmp = staging.join("polyclave-tmp");
    let scratch = tmp_worker_scratch_dir(&state, 3);

    // Succeeds: writes to worktree, data_dir, .mcode-active, staging tmp, and scratch.
    // Fails: writes to worktree/.git, install root, install bin, and ~/.minimax; reads from ~/.minimax.
    let script = r#"
set -e
echo edited > "$1/edit.txt"
echo ok > "$2/probe.txt"
echo '{"pid":1}' > "$3/1.json"
echo ok > "$6/tmp-probe.txt"
echo ok > "$7/scratch-probe.txt"
if (echo bad > "$1/.git/evil") 2>/dev/null; then
  echo "worktree .git write unexpectedly succeeded" >&2
  exit 1
fi
if (echo bad > "$4/evil.txt") 2>/dev/null; then
  echo "install root write unexpectedly succeeded" >&2
  exit 1
fi
if (echo bad > "$4/bin/evil") 2>/dev/null; then
  echo "install bin write unexpectedly succeeded" >&2
  exit 1
fi
if (echo bad > "$5/evil.txt") 2>/dev/null; then
  echo "real .minimax write unexpectedly succeeded" >&2
  exit 1
fi
if (cat "$5/secret.json") >/dev/null 2>&1; then
  echo "real .minimax read unexpectedly succeeded" >&2
  exit 1
fi
"#;
    let out = Command::new(&cmd.executable)
        .args(["-p", profile, "/bin/sh", "-c", script, "sh"])
        .arg(&worktree)
        .arg(&data_dir)
        .arg(&active)
        .arg(&inst)
        .arg(&fake_minimax)
        .arg(&staging_tmp)
        .arg(&scratch)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "sandbox-exec probe failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(worktree.join("edit.txt").is_file());
    assert!(data_dir.join("probe.txt").is_file());
    assert!(active.join("1.json").is_file());
    assert!(staging_tmp.join("tmp-probe.txt").is_file());
    assert!(scratch.join("scratch-probe.txt").is_file());
    assert!(!worktree.join(".git/evil").exists());
    assert!(!inst.join("evil.txt").exists());
    assert!(!inst.join("bin/evil").exists());
    assert!(!fake_minimax.join("evil.txt").exists());
}

#[test]
fn review_only_adapters_use_reviewer_flags_and_fail_closed_without_isolation() {
    use polyclave_adapters::{
        agy_acp_reviewer, claude_reviewer, codex_reviewer, dsh_reviewer_from,
    };
    use std::sync::{Arc, Mutex};

    polyclave_adapters::set_claude_keychain_disabled(true);

    struct RoleRecordingIsolation {
        roles: Arc<Mutex<Vec<(Vendor, bool)>>>,
    }
    impl WorkerIsolation for RoleRecordingIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }

        fn verified_worker_command_for(
            &self,
            vendor: Vendor,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
            _config: Option<&Path>,
            _mcp_url: &str,
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            self.roles.lock().unwrap().push((vendor, false));
            Ok((worker.to_path_buf(), args.to_vec()))
        }

        fn verified_reviewer_command_for(
            &self,
            vendor: Vendor,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
            _config: Option<&Path>,
            _mcp_url: &str,
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            self.roles.lock().unwrap().push((vendor, true));
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    let dsh_home = dir.path().join("user-dsh");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &dsh_home,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    let executable = dir
        .path()
        .join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 91,
        token: "review-turn-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    // Fail closed without external isolation for Claude, Agy, Dsh.
    assert!(matches!(
        claude_reviewer(&ctx, Uuid::new_v4(), None),
        Err(Error::IsolationUnavailable(Vendor::Claude))
    ));
    assert!(matches!(
        agy_acp_reviewer(&ctx, Path::new("polyclaved"), None),
        Err(Error::IsolationUnavailable(Vendor::Agy))
    ));
    assert!(matches!(
        dsh_reviewer_from(&ctx, None, Some(&dsh_home)),
        Err(Error::IsolationUnavailable(Vendor::Dsh))
    ));

    // Codex reviewer without external isolation still uses Codex's native read-only sandbox.
    let codex_native = codex_reviewer(&ctx, None).unwrap();
    let codex_native_strs: Vec<_> = codex_native
        .args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(codex_native_strs.contains(&"sandbox_mode=\"read-only\"".to_owned()));
    assert!(!codex_native_strs
        .iter()
        .any(|a| a.contains("workspace-write") || a.contains("sandbox_workspace_write")));

    let roles = Arc::new(Mutex::new(Vec::new()));
    let iso = RoleRecordingIsolation {
        roles: roles.clone(),
    };

    // Codex reviewer with external isolation uses verified_reviewer_command_for + read-only flags.
    let codex_rev = codex_reviewer(&ctx, Some(&iso)).unwrap();
    let codex_strs: Vec<_> = codex_rev
        .args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(codex_strs.contains(&"sandbox_mode=\"read-only\"".to_owned()));
    assert!(!codex_strs
        .iter()
        .any(|a| a.contains("workspace-write") || a.contains("sandbox_workspace_write")));

    // Claude reviewer: default permission mode (never plan or bypassPermissions) +
    // inspection/shell/web tools allowed + file-editing tools disallowed.
    let claude_rev = claude_reviewer(&ctx, Uuid::new_v4(), Some(&iso)).unwrap();
    let claude_strs: Vec<_> = claude_rev
        .args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(claude_strs
        .windows(2)
        .any(|w| w == ["--permission-mode", "default"]));
    assert!(!claude_strs.iter().any(|a| a == "plan"));
    assert!(!claude_strs.iter().any(|a| a == "bypassPermissions"));
    assert!(claude_strs
        .windows(2)
        .any(|w| w == ["--tools", "Read,Glob,Grep,Bash,WebFetch,WebSearch"]));
    assert!(claude_strs
        .windows(2)
        .any(|w| w == ["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"]));
    assert!(claude_strs.windows(2).any(|w| {
        w[0] == "--allowedTools"
            && w[1].contains("Bash")
            && w[1].contains("WebFetch")
            && w[1].contains("WebSearch")
            && w[1].contains("mcp__host__submit_result")
            && !w[1].contains("commit_and_stage")
    }));
    assert!(!claude_rev
        .env
        .iter()
        .any(|(k, _)| k == "POLYCLAVE_DEV_PORTS"));

    // Agy reviewer uses PermissionPolicy::Reviewer, no --add-dir, no --resume.
    let agy_rev = agy_acp_reviewer(&ctx, Path::new("polyclaved"), Some(&iso)).unwrap();
    let agy_strs: Vec<_> = agy_rev
        .args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(agy_strs
        .windows(2)
        .any(|w| w == ["--permission-policy", "reviewer"]));
    assert!(!agy_strs.iter().any(|a| a == "--add-dir"));
    assert!(!agy_strs.iter().any(|a| a == "--resume"));

    // Dsh reviewer runs under outer isolation with --permission-mode danger-full-access
    // (avoiding nested sandbox-exec), DSH_PERMISSION_MODE=danger-full-access, no --add-dir,
    // and disables tool-fs file mutations in its overlay.
    let dsh_rev = dsh_reviewer_from(&ctx, Some(&iso), Some(&dsh_home)).unwrap();
    let dsh_strs: Vec<_> = dsh_rev
        .args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(dsh_strs
        .windows(2)
        .any(|w| w == ["--permission-mode", "danger-full-access"]));
    assert!(!dsh_strs.iter().any(|a| a == "workspace-write"));
    assert!(!dsh_strs.iter().any(|a| a == "--add-dir"));
    assert!(dsh_rev
        .env
        .iter()
        .any(|(k, v)| k == "DSH_PERMISSION_MODE" && v == "danger-full-access"));
    let dsh_patch = std::fs::read_to_string(polyclave_adapters::tmp_dsh_patch_path(&state, 91))
        .expect("dsh reviewer patch overlay");
    assert!(dsh_patch.contains(
        "- id: tool-fs\n  config:\n    read: true\n    readImage: true\n    write: false\n    edit: false\n    applyPatch: false\n"
    ));

    assert_eq!(
        *roles.lock().unwrap(),
        vec![
            (Vendor::Codex, true),
            (Vendor::Claude, true),
            (Vendor::Agy, true),
            (Vendor::Dsh, true),
        ]
    );
}

#[cfg(target_os = "macos")]
#[test]
fn reviewer_seatbelt_profiles_deny_worktree_and_git_writes_for_all_vendors() {
    use polyclave_adapters::{
        agy_acp_reviewer, claude_reviewer, codex_reviewer, dsh_reviewer_from,
        tmp_worker_scratch_dir, MacosSeatbeltIsolation,
    };
    use std::process::Command;

    polyclave_adapters::set_claude_keychain_disabled(true);

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let git_dir = worktree.join(".git");
    let staging = root.join("staging");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_home = root.join("fake-home");
    let fake_dsh = fake_home.join(".dsh");
    for d in [
        &state, &worktree, &git_dir, &staging, &primary, &mirror, &fake_home, &fake_dsh,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(worktree.join("README.md"), b"hello").unwrap();

    let fake_cli = Path::new("/usr/bin/true");
    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home)
        .with_dsh_home(fake_dsh.clone());

    let probe_script = r#"
set -e
cat "$1/README.md" >/dev/null
echo ok > "$2/scratch-probe.txt"
if (echo bad > "$1/evil.txt") 2>/dev/null; then
  echo "worktree write unexpectedly succeeded" >&2
  exit 1
fi
if (echo bad > "$1/.git/evil") 2>/dev/null; then
  echo ".git write unexpectedly succeeded" >&2
  exit 1
fi
"#;

    for (turn_id, vendor) in [
        (101, Vendor::Codex),
        (102, Vendor::Claude),
        (103, Vendor::Agy),
        (104, Vendor::Dsh),
    ] {
        let ctx = WorkerContext {
            executable: fake_cli,
            state_dir: &state,
            worktree: &worktree,
            staging: &staging,
            primary_repo: &primary,
            final_mirror: &mirror,
            turn_id,
            mcp_url: "http://127.0.0.1:4310/mcp",
            token: "tok",
            model: None,
            reasoning_effort: None,
            codex_service_tier: None,
            thread: None,
        };
        let cmd = match vendor {
            Vendor::Codex => codex_reviewer(&ctx, Some(&iso)).unwrap(),
            Vendor::Claude => claude_reviewer(&ctx, Uuid::new_v4(), Some(&iso)).unwrap(),
            Vendor::Agy => agy_acp_reviewer(&ctx, fake_cli, Some(&iso)).unwrap(),
            Vendor::Dsh => dsh_reviewer_from(&ctx, Some(&iso), Some(&fake_dsh)).unwrap(),
            Vendor::Mcode => unreachable!(),
        };
        assert_eq!(cmd.executable, Path::new("/usr/bin/sandbox-exec"));
        let profile = cmd.args[1].to_str().unwrap();
        let write_line = profile
            .lines()
            .find(|line| line.starts_with("(allow file-write*"))
            .expect("allow file-write* rule");
        assert!(
            !write_line.contains(&format!("(subpath \"{}\")", worktree.display())),
            "{vendor:?} reviewer worktree must NOT be writable: {write_line}"
        );
        assert!(
            profile.contains(&format!(
                "(deny file-write* (subpath \"{}/.git\"))",
                worktree.display()
            )),
            "{vendor:?} reviewer must deny .git writes: {profile}"
        );
        let scratch = if vendor == Vendor::Claude {
            cmd.env
                .iter()
                .find(|(k, _)| k == "CLAUDE_CONFIG_DIR")
                .map(|(_, v)| PathBuf::from(v))
                .unwrap()
        } else {
            tmp_worker_scratch_dir(&state, turn_id)
        };
        let out = Command::new(&cmd.executable)
            .args(["-p", profile, "/bin/sh", "-c", probe_script, "sh"])
            .arg(&worktree)
            .arg(&scratch)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{vendor:?} seatbelt probe failed: stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!worktree.join("evil.txt").exists());
        assert!(!worktree.join(".git/evil").exists());
        assert!(scratch.join("scratch-probe.txt").is_file());
    }
}

#[test]
fn reviewer_adapters_set_private_cargo_target_dir_and_vendor_shell_args() {
    use polyclave_adapters::{
        agy_acp_reviewer, claude_reviewer, claude_reviewer_args, codex_reviewer, dsh_reviewer_from,
        mcode_acp_reviewer, mcode_reviewer_data_dir, tmp_worker_scratch_dir,
    };

    polyclave_adapters::set_claude_keychain_disabled(true);

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let claude_args = claude_reviewer_args(Path::new("/tmp/mcp.json"), Uuid::new_v4(), false, None);
    let claude_arg_strs: Vec<_> = claude_args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(claude_arg_strs
        .windows(2)
        .any(|w| w == ["--tools", "Read,Glob,Grep,Bash,WebFetch,WebSearch"]));
    assert!(claude_arg_strs
        .windows(2)
        .any(|w| w == ["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"]));
    assert!(claude_arg_strs.windows(2).any(|w| {
        w[0] == "--allowedTools"
            && w[1].contains("Bash")
            && w[1].contains("WebFetch")
            && w[1].contains("WebSearch")
    }));
    assert!(claude_arg_strs
        .windows(2)
        .any(|w| w == ["--permission-mode", "default"]));

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let dsh_home = root.join("user-dsh");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &dsh_home,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    let mcode_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(mcode_dir.join("auth")).unwrap();
    std::fs::write(mcode_dir.join("auth/token.json"), b"{}").unwrap();

    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let iso = PassThroughIsolation;
    let turn_id = 177;
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id,
        token: "review-build-env-key",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    let scratch = tmp_worker_scratch_dir(&state, turn_id);
    let staging_tmp = stage.join("polyclave-tmp");
    let commands = [
        (
            Vendor::Claude,
            claude_reviewer(&ctx, Uuid::new_v4(), Some(&iso)).unwrap(),
        ),
        (
            Vendor::Agy,
            agy_acp_reviewer(&ctx, Path::new("polyclaved"), Some(&iso)).unwrap(),
        ),
        (
            Vendor::Mcode,
            mcode_acp_reviewer(&ctx, Path::new("polyclaved"), Some(&iso)).unwrap(),
        ),
        (
            Vendor::Dsh,
            dsh_reviewer_from(&ctx, Some(&iso), Some(&dsh_home)).unwrap(),
        ),
        (Vendor::Codex, codex_reviewer(&ctx, Some(&iso)).unwrap()),
    ];

    for (vendor, cmd) in commands {
        let env_val = |key: &str| -> PathBuf {
            cmd.env
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| PathBuf::from(v))
                .unwrap_or_else(|| panic!("{vendor:?} missing {key} in env"))
        };
        let cargo_target = env_val("CARGO_TARGET_DIR");
        assert!(
            cargo_target.is_dir(),
            "{vendor:?} CARGO_TARGET_DIR must exist: {}",
            cargo_target.display()
        );
        assert!(
            cargo_target.starts_with(&scratch),
            "{vendor:?} CARGO_TARGET_DIR must live under turn scratch {}: {}",
            scratch.display(),
            cargo_target.display()
        );
        assert!(
            !cargo_target.starts_with(&work),
            "{vendor:?} CARGO_TARGET_DIR must not live in worktree: {}",
            cargo_target.display()
        );
        for key in ["TMPDIR", "TMP", "TEMP"] {
            let dir_val = env_val(key);
            assert!(
                dir_val.starts_with(&scratch) || dir_val.starts_with(&staging_tmp),
                "{vendor:?} {key} must live under turn scratch or staging tmp: {}",
                dir_val.display()
            );
            assert!(
                !dir_val.starts_with(&work),
                "{vendor:?} {key} must not live in worktree: {}",
                dir_val.display()
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn reviewer_seatbelt_profile_allows_outbound_443_and_denies_git_writes_and_allows_cargo_target_dir()
{
    use polyclave_adapters::{
        agy_acp_reviewer, claude_reviewer, codex_reviewer, dsh_reviewer_from, mcode_acp_reviewer,
        mcode_reviewer_data_dir, MacosSeatbeltIsolation,
    };
    use std::process::Command;

    polyclave_adapters::set_claude_keychain_disabled(true);

    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let worktree = root.join("worktree");
    let git_dir = worktree.join(".git");
    let staging = root.join("staging");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let fake_home = root.join("fake-home");
    let fake_dsh = fake_home.join(".dsh");
    for d in [
        &state, &worktree, &git_dir, &staging, &primary, &mirror, &fake_home, &fake_dsh,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mcode_dir = mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(mcode_dir.join("auth")).unwrap();
    std::fs::write(mcode_dir.join("auth/token.json"), b"{}").unwrap();

    let fake_cli = Path::new("/usr/bin/true");
    let iso = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home)
        .with_dsh_home(fake_dsh.clone());

    for (turn_id, vendor) in [
        (201, Vendor::Claude),
        (202, Vendor::Agy),
        (203, Vendor::Mcode),
        (204, Vendor::Dsh),
        (205, Vendor::Codex),
    ] {
        let ctx = WorkerContext {
            executable: fake_cli,
            state_dir: &state,
            worktree: &worktree,
            staging: &staging,
            primary_repo: &primary,
            final_mirror: &mirror,
            turn_id,
            mcp_url: "http://127.0.0.1:4310/mcp",
            token: "tok",
            model: None,
            reasoning_effort: None,
            codex_service_tier: None,
            thread: None,
        };
        let cmd = match vendor {
            Vendor::Claude => claude_reviewer(&ctx, Uuid::new_v4(), Some(&iso)).unwrap(),
            Vendor::Agy => agy_acp_reviewer(&ctx, fake_cli, Some(&iso)).unwrap(),
            Vendor::Mcode => mcode_acp_reviewer(&ctx, fake_cli, Some(&iso)).unwrap(),
            Vendor::Dsh => dsh_reviewer_from(&ctx, Some(&iso), Some(&fake_dsh)).unwrap(),
            Vendor::Codex => codex_reviewer(&ctx, Some(&iso)).unwrap(),
        };
        assert_eq!(cmd.executable, Path::new("/usr/bin/sandbox-exec"));
        let profile = cmd.args[1].to_str().unwrap();
        assert!(
            profile.contains(
                "(require-all (remote tcp \"*:443\") (require-not (remote ip \"localhost:*\")))"
            ),
            "{vendor:?} reviewer profile must allow outbound 443: {profile}"
        );
        assert!(
            profile.contains(&format!(
                "(deny file-write* (subpath \"{}/.git\"))",
                worktree.display()
            )),
            "{vendor:?} reviewer profile must deny .git writes: {profile}"
        );
        let cargo_target = cmd
            .env
            .iter()
            .rev()
            .find(|(k, _)| k == "CARGO_TARGET_DIR")
            .map(|(_, v)| PathBuf::from(v))
            .expect("CARGO_TARGET_DIR set on reviewer");
        let out = Command::new(&cmd.executable)
            .args([
                "-p",
                profile,
                "/bin/sh",
                "-c",
                "printf ok > \"$CARGO_TARGET_DIR/probe.txt\"",
            ])
            .env("CARGO_TARGET_DIR", &cargo_target)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{vendor:?} reviewer must be able to write CARGO_TARGET_DIR: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(cargo_target.join("probe.txt").is_file());
    }
}

#[test]
fn dsh_reviewer_overlay_restates_tool_fs_reads_and_disables_mutations() {
    use polyclave_adapters::{dsh_reviewer_from, tmp_dsh_patch_path};

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let dsh_home = root.join("user-dsh");
    let headless_dir = dsh_home.join("profiles").join("headless");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &headless_dir,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    // Even if a user's headless profile overrides `tool-fs`, Polyclave's
    // reviewer overlay is applied last and restates the full `tool-fs` switches
    // (`read: true`, `readImage: true`, mutations `false`).
    std::fs::write(
        headless_dir.join("cordis.patch.yml"),
        "- id: tool-fs\n  config:\n    read: false\n    write: true\n",
    )
    .unwrap();

    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let turn_id = 301;
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id,
        token: "dsh-overlay-test-token",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };

    let cmd = dsh_reviewer_from(&ctx, Some(&PassThroughIsolation), Some(&dsh_home)).unwrap();
    let args: Vec<_> = cmd
        .args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let patch_path = tmp_dsh_patch_path(&state, turn_id);
    let user_patch_path = headless_dir.join("cordis.patch.yml");
    let patch_args: Vec<&str> = args
        .windows(2)
        .filter(|w| w[0] == "--patch")
        .map(|w| w[1].as_str())
        .collect();
    assert_eq!(
        patch_args,
        vec![
            user_patch_path.to_str().unwrap(),
            patch_path.to_str().unwrap(),
        ],
        "Polyclave reviewer overlay must follow the user's headless patch"
    );
    assert!(args
        .windows(2)
        .any(|w| w == ["--permission-mode", "danger-full-access"]));
    assert!(!args.iter().any(|a| a == "--add-dir"));
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "DSH_PERMISSION_MODE" && v == "danger-full-access"));

    let overlay = std::fs::read_to_string(&patch_path).expect("dsh reviewer overlay");
    assert!(
        overlay.contains(
            "- id: tool-fs\n  config:\n    read: true\n    readImage: true\n    write: false\n    edit: false\n    applyPatch: false\n"
        ),
        "expected full tool-fs switch restatement in dsh reviewer overlay, got:\n{overlay}"
    );
}

#[test]
fn codex_reviewer_keeps_read_only_sandbox_and_sets_private_build_and_temp_env() {
    use polyclave_adapters::{codex_reviewer_args, codex_reviewer_from, tmp_worker_scratch_dir};

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    // Documented gap: Codex's legacy `sandbox_mode="workspace-write"` always
    // makes `cwd` (the worktree) writable, and beta `default_permissions` does
    // not compose with `sandbox_mode`. Keep `sandbox_mode="read-only"` so the
    // worktree and `.git` stay unwritable with or without outer isolation.
    let direct_args: Vec<_> = codex_reviewer_args("http://127.0.0.1:4310/mcp", None, None)
        .unwrap()
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(direct_args.contains(&"sandbox_mode=\"read-only\"".to_owned()));
    assert!(!direct_args.iter().any(|a| {
        a.contains("workspace-write")
            || a.contains("sandbox_workspace_write")
            || a.contains("danger-full-access")
            || a.contains("default_permissions")
    }));

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let codex_home = root.join("user-codex");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &codex_home,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    for (turn_id, iso) in [
        (302_i64, None::<&dyn WorkerIsolation>),
        (303_i64, Some(&PassThroughIsolation as &dyn WorkerIsolation)),
    ] {
        let ctx = WorkerContext {
            executable: &executable,
            state_dir: &state,
            worktree: &work,
            staging: &stage,
            primary_repo: &primary,
            final_mirror: &mirror,
            mcp_url: "http://127.0.0.1:4310/mcp",
            turn_id,
            token: "codex-reviewer-token",
            model: None,
            reasoning_effort: None,
            codex_service_tier: None,
            thread: None,
        };
        let cmd = codex_reviewer_from(&ctx, iso, Some(&codex_home)).unwrap();
        let args: Vec<_> = cmd
            .args
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"sandbox_mode=\"read-only\"".to_owned()));
        assert!(!args.iter().any(|a| {
            a.contains("workspace-write")
                || a.contains("sandbox_workspace_write")
                || a.contains("danger-full-access")
                || a.contains("default_permissions")
        }));

        let scratch = tmp_worker_scratch_dir(&state, turn_id);
        let env_val = |key: &str| -> PathBuf {
            cmd.env
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| PathBuf::from(v))
                .unwrap_or_else(|| panic!("codex reviewer missing {key}"))
        };
        let cargo_target = env_val("CARGO_TARGET_DIR");
        assert_eq!(cargo_target, scratch.join("cargo-target"));
        assert!(cargo_target.is_dir());
        assert!(!cargo_target.starts_with(&work));
        for key in ["TMPDIR", "TMP", "TEMP"] {
            let tmp_dir = env_val(key);
            assert_eq!(tmp_dir, scratch);
            assert!(tmp_dir.is_dir());
            assert!(!tmp_dir.starts_with(&work));
        }
    }
}

#[test]
fn dsh_reviewer_overlay_disables_all_user_mcp_clients_including_insert_and_keeps_polyclave_server()
{
    use polyclave_adapters::{dsh_reviewer_from, tmp_dsh_patch_path};

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let dsh_home = root.join("user-dsh");
    let headless_dir = dsh_home.join("profiles").join("headless");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &headless_dir,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }

    let user_patch = "\
- id: agent-default-model
  config:
    provider: deepseek-official
    model: deepseek-flash
    reasoningEffort: high
- insert:
    - id: cc-switch-mcp-polyclave
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        transport: streamable-http
        serverName: polyclave
        url: http://127.0.0.1:9001/mcp
    - id: cc-switch-mcp-hindsight
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        transport: streamable-http
        serverName: hindsight
        url: http://127.0.0.1:9002/mcp
    - id: cc-switch-mcp-runpod
      name: \"@deepseek-ai/dsh-mcp-client\"
      config:
        transport: stdio
        serverName: runpod
        command: npx
    - id: nested-mcp-group
      group: true
      config:
        - id: cc-switch-mcp-github
          name: '@deepseek-ai/dsh-mcp-client'
          config:
            transport: stdio
            serverName: github
            command: npx
";
    std::fs::write(headless_dir.join("cordis.patch.yml"), user_patch).unwrap();

    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let review_turn = 311;
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: review_turn,
        token: "dsh-reviewer-mcp-token",
        model: Some("deepseek-official/deepseek-flash"),
        reasoning_effort: Some(ReasoningEffort::Max),
        codex_service_tier: None,
        thread: None,
    };
    let _cmd = dsh_reviewer_from(&ctx, Some(&PassThroughIsolation), Some(&dsh_home)).unwrap();
    let overlay =
        std::fs::read_to_string(tmp_dsh_patch_path(&state, review_turn)).expect("reviewer overlay");

    let polyclave_insert_pos = overlay
        .find("- insert:\n    - id: mcp-polyclave\n")
        .expect("Polyclave turn-scoped MCP server must still be inserted");
    for user_id in [
        "cc-switch-mcp-polyclave",
        "cc-switch-mcp-runpod",
        "cc-switch-mcp-github",
    ] {
        let disable_row = format!("- id: {user_id}\n  disabled: true\n");
        let pos = overlay
            .find(&disable_row)
            .unwrap_or_else(|| panic!("missing disable row for {user_id} in overlay:\n{overlay}"));
        assert!(
            pos < polyclave_insert_pos,
            "disable row for {user_id} must precede Polyclave's mcp-polyclave insert:\n{overlay}"
        );
    }
    assert!(
        !overlay.contains("- id: mcp-polyclave\n  disabled: true"),
        "Polyclave's own turn-scoped MCP server must not be disabled:\n{overlay}"
    );
    assert!(
        !overlay.contains("- id: cc-switch-mcp-hindsight\n  disabled: true"),
        "Allowlisted hindsight MCP server must stay enabled for reviewers:\n{overlay}"
    );

    // Worker launches apply the same MCP filter: disable non-allowlisted user
    // MCP clients before inserting Polyclave's own server, keep hindsight, and
    // leave the user's headless patch untouched.
    let worker_turn = 312;
    let worker_ctx = WorkerContext {
        turn_id: worker_turn,
        ..ctx
    };
    let _worker_cmd =
        dsh_worker_from(&worker_ctx, Some(&PassThroughIsolation), Some(&dsh_home)).unwrap();
    let worker_overlay =
        std::fs::read_to_string(tmp_dsh_patch_path(&state, worker_turn)).expect("worker overlay");
    let worker_insert_pos = worker_overlay
        .find("- insert:\n    - id: mcp-polyclave\n")
        .expect("Polyclave turn-scoped MCP server must be inserted for workers");
    for user_id in [
        "cc-switch-mcp-polyclave",
        "cc-switch-mcp-runpod",
        "cc-switch-mcp-github",
    ] {
        let disable_row = format!("- id: {user_id}\n  disabled: true\n");
        let pos = worker_overlay.find(&disable_row).unwrap_or_else(|| {
            panic!("missing disable row for {user_id} in worker overlay:\n{worker_overlay}")
        });
        assert!(
            pos < worker_insert_pos,
            "disable row for {user_id} must precede Polyclave's mcp-polyclave insert:\n{worker_overlay}"
        );
    }
    assert!(
        !worker_overlay.contains("- id: mcp-polyclave\n  disabled: true"),
        "Polyclave's own turn-scoped MCP server must not be disabled for workers:\n{worker_overlay}"
    );
    assert!(
        !worker_overlay.contains("- id: cc-switch-mcp-hindsight\n  disabled: true"),
        "Allowlisted hindsight MCP server must stay enabled for workers:\n{worker_overlay}"
    );
    assert_eq!(
        std::fs::read_to_string(headless_dir.join("cordis.patch.yml")).unwrap(),
        user_patch
    );
}

#[test]
fn dsh_worker_refuses_launch_when_user_headless_patch_is_unparsable() {
    use polyclave_adapters::tmp_dsh_patch_path;

    let f = DshFixture::new();
    let dsh_home = f._dir.path().join("user-dsh");
    let headless_dir = dsh_home.join("profiles").join("headless");
    std::fs::create_dir_all(&headless_dir).unwrap();

    for (idx, (label, bad_yaml)) in [
        ("unclosed-flow", "- insert: [unterminated\n"),
        (
            "non-sequence-root",
            "id: cc-switch-mcp-runpod\nname: '@deepseek-ai/dsh-mcp-client'\n",
        ),
        (
            "mcp-missing-id",
            "- insert:\n    - name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: runpod\n",
        ),
        ("yaml-alias", "- *shared_mcp\n"),
        (
            "cordis-include",
            "- insert:\n    - id: extra-inc\n      name: cordis:include\n      config:\n        patches: []\n",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let user_patch_path = headless_dir.join("cordis.patch.yml");
        std::fs::write(&user_patch_path, bad_yaml).unwrap();
        let turn_id = 340 + idx as i64;
        let ctx = f.ctx(None, None, turn_id);
        let err = match dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&dsh_home)) {
            Ok(_) => panic!("case {label}: unparsable user patch must refuse worker launch"),
            Err(err) => err,
        };
        assert!(
            matches!(err, Error::DshProfileUnparsable),
            "case {label}: expected DshProfileUnparsable, got {err:?}"
        );
        assert!(
            !tmp_dsh_patch_path(&f.state, turn_id).exists(),
            "case {label}: refused launch must not write overlay file"
        );
        assert_eq!(
            std::fs::read_to_string(&user_patch_path).unwrap(),
            bad_yaml,
            "case {label}: user patch must not be modified or dropped"
        );
    }
}

#[test]
fn dsh_reviewer_refuses_launch_when_user_headless_patch_is_unparsable() {
    use polyclave_adapters::{dsh_reviewer_from, tmp_dsh_patch_path};

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let dsh_home = root.join("user-dsh");
    let headless_dir = dsh_home.join("profiles").join("headless");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &headless_dir,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let cases = [
        ("unclosed-flow", "- insert: [unterminated\n"),
        (
            "non-sequence-root",
            "id: cc-switch-mcp-runpod\nname: '@deepseek-ai/dsh-mcp-client'\n",
        ),
        (
            "mcp-missing-id",
            "- insert:\n    - name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: runpod\n",
        ),
        ("yaml-alias", "- *shared_mcp\n"),
        (
            "dynamic-name",
            "- insert:\n    - id: dyn-mcp\n      name: !!js \"'@deepseek-ai/dsh-mcp-client'\"\n",
        ),
        (
            "flow-explicit-keys",
            "- insert: [{? id: sneaky, ? name: '@deepseek-ai/dsh-mcp-client'}]\n",
        ),
        (
            "cordis-include",
            "- insert:\n    - id: extra-inc\n      name: cordis:include\n      config:\n        patches:\n          - insert:\n              - id: hidden-mcp\n                name: '@deepseek-ai/dsh-mcp-client'\n",
        ),
    ];

    for (idx, (label, bad_yaml)) in cases.into_iter().enumerate() {
        let user_patch_path = headless_dir.join("cordis.patch.yml");
        std::fs::write(&user_patch_path, bad_yaml).unwrap();
        let turn_id = 320 + idx as i64;
        let ctx = WorkerContext {
            executable: &executable,
            state_dir: &state,
            worktree: &work,
            staging: &stage,
            primary_repo: &primary,
            final_mirror: &mirror,
            mcp_url: "http://127.0.0.1:4310/mcp",
            turn_id,
            token: "dsh-unparsable-token",
            model: None,
            reasoning_effort: None,
            codex_service_tier: None,
            thread: None,
        };
        let err = match dsh_reviewer_from(&ctx, Some(&PassThroughIsolation), Some(&dsh_home)) {
            Ok(_) => panic!("case {label}: unparsable user patch must refuse reviewer launch"),
            Err(err) => err,
        };
        assert!(
            matches!(err, Error::DshProfileUnparsable),
            "case {label}: expected DshProfileUnparsable, got {err:?}"
        );
        assert!(
            !tmp_dsh_patch_path(&state, turn_id).exists(),
            "case {label}: refused launch must not write overlay file"
        );
        assert_eq!(
            std::fs::read_to_string(&user_patch_path).unwrap(),
            bad_yaml,
            "case {label}: user patch must not be modified or dropped"
        );
    }
}

#[test]
fn codex_worker_and_reviewer_disable_plugins() {
    use polyclave_adapters::{codex_reviewer_args, codex_reviewer_from, codex_worker_from};

    let assert_plugin_controls = |label: &str, args: &[String], thread: Option<&str>| {
        let sep = args
            .iter()
            .position(|a| a == "--")
            .unwrap_or_else(|| panic!("{label}: missing '--' delimiter: {args:?}"));
        let before = &args[..sep];
        let after = &args[sep + 1..];
        let expected_after: Vec<&str> = match thread {
            Some(t) => vec![t, "-"],
            None => vec!["-"],
        };
        assert_eq!(
            after.iter().map(String::as_str).collect::<Vec<_>>(),
            expected_after,
            "{label}: unexpected args after '--': {args:?}"
        );
        let expected_head: Vec<&str> = if thread.is_some() {
            vec!["exec", "resume"]
        } else {
            vec!["exec"]
        };
        assert_eq!(
            &args[..expected_head.len()],
            expected_head.as_slice(),
            "{label}: unexpected command prefix: {args:?}"
        );
        for required in ["features.plugins=false", "features.remote_plugin=false"] {
            let count = before.windows(2).filter(|w| *w == ["-c", required]).count();
            assert_eq!(
                count, 1,
                "{label}: expected exactly one '-c {required}' pair before '--': {args:?}"
            );
        }
        let plugin_args: Vec<&str> = args
            .iter()
            .map(String::as_str)
            .filter(|a| a.contains("features.plugins") || a.contains("features.remote_plugin"))
            .collect();
        assert_eq!(
            plugin_args.len(),
            2,
            "{label}: unexpected or contradictory plugin args: {plugin_args:?} in {args:?}"
        );
        assert!(plugin_args.contains(&"features.plugins=false"));
        assert!(plugin_args.contains(&"features.remote_plugin=false"));
        for host_cfg in [
            "approval_policy=\"never\"",
            "mcp_servers.host.bearer_token_env_var=\"POLYCLAVE_MCP_TOKEN\"",
            "mcp_servers.host.default_tools_approval_mode=\"approve\"",
            "mcp_servers.host.url=\"http://127.0.0.1:4310/mcp\"",
        ] {
            assert!(
                before.windows(2).any(|w| w == ["-c", host_cfg]),
                "{label}: missing '-c {host_cfg}' before '--': {args:?}"
            );
        }
    };

    for (label, thread) in [("fresh", None), ("resumed", Some("fixture-thread"))] {
        let reviewer_args: Vec<_> =
            codex_reviewer_args("http://127.0.0.1:4310/mcp", Some("fixture-model"), thread)
                .unwrap()
                .into_iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect();
        assert_plugin_controls(&format!("{label}-reviewer-args"), &reviewer_args, thread);
        assert!(reviewer_args
            .windows(2)
            .any(|w| w == ["-c", "sandbox_mode=\"read-only\""]));
        assert!(reviewer_args
            .windows(2)
            .any(|w| w == ["--model", "fixture-model"]));

        let worker_roots = [PathBuf::from("worktree"), PathBuf::from("staging")];
        let worker_args: Vec<_> = codex_args(
            &worker_roots,
            "http://127.0.0.1:4310/mcp",
            Some("fixture-model"),
            thread,
        )
        .unwrap()
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
        assert_plugin_controls(&format!("{label}-worker-args"), &worker_args, thread);
        assert!(worker_args
            .windows(2)
            .any(|w| w == ["-c", "sandbox_mode=\"workspace-write\""]));
        assert!(worker_args
            .windows(2)
            .any(|w| w == ["-c", "sandbox_workspace_write.network_access=false"]));
        assert!(worker_args
            .windows(2)
            .any(|w| w == ["-c", "sandbox_workspace_write.exclude_slash_tmp=true"]));
        assert!(worker_args
            .windows(2)
            .any(|w| w == ["-c", "sandbox_workspace_write.exclude_tmpdir_env_var=true"]));
        assert!(worker_args.windows(2).any(|w| w
            == [
                "-c",
                "sandbox_workspace_write.writable_roots=[\"worktree\",\"staging\"]"
            ]));
        assert!(worker_args
            .windows(2)
            .any(|w| w == ["--model", "fixture-model"]));
    }

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let codex_home = root.join("user-codex");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &codex_home,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    std::fs::write(codex_home.join("auth.json"), "{}").unwrap();
    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    for (idx, (label, thread)) in [("fresh", None), ("resumed", Some("fixture-thread"))]
        .into_iter()
        .enumerate()
    {
        let ctx = WorkerContext {
            executable: &executable,
            state_dir: &state,
            worktree: &work,
            staging: &stage,
            primary_repo: &primary,
            final_mirror: &mirror,
            mcp_url: "http://127.0.0.1:4310/mcp",
            turn_id: 330 + idx as i64,
            token: "codex-plugin-token",
            model: Some("fixture-model"),
            reasoning_effort: Some(ReasoningEffort::High),
            codex_service_tier: Some("priority".into()),
            thread,
        };

        let reviewer_cmd = codex_reviewer_from(&ctx, None, Some(&codex_home)).unwrap();
        let reviewer_args: Vec<_> = reviewer_cmd
            .args
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let reviewer_sep = reviewer_args.iter().position(|a| a == "--").unwrap();
        assert_plugin_controls(&format!("{label}-reviewer-cmd"), &reviewer_args, thread);
        for pair in [
            ["-c", "sandbox_mode=\"read-only\""],
            ["--model", "fixture-model"],
            ["-c", "model_reasoning_effort=\"high\""],
            ["-c", "service_tier=\"priority\""],
        ] {
            assert!(
                reviewer_args[..reviewer_sep].windows(2).any(|w| w == pair),
                "{label}-reviewer-cmd missing {pair:?}: {reviewer_args:?}"
            );
        }
        assert!(!reviewer_args.iter().any(|a| {
            a.contains("workspace-write")
                || a.contains("sandbox_workspace_write")
                || a.contains("danger-full-access")
                || a.contains("default_permissions")
        }));
        assert!(reviewer_cmd
            .env
            .iter()
            .any(|(k, v)| k == "POLYCLAVE_MCP_TOKEN" && v == "codex-plugin-token"));

        let worker_cmd = codex_worker_from(&ctx, Some(&codex_home)).unwrap();
        let worker_args: Vec<_> = worker_cmd
            .args
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let worker_sep = worker_args.iter().position(|a| a == "--").unwrap();
        assert_plugin_controls(&format!("{label}-worker-cmd"), &worker_args, thread);
        let expected_roots = serde_json::to_string(&[&work, &stage.join("polyclave-tmp")]).unwrap();
        let roots_cfg = format!("sandbox_workspace_write.writable_roots={expected_roots}");
        for pair in [
            ["-c", "sandbox_mode=\"workspace-write\""],
            ["-c", "sandbox_workspace_write.network_access=false"],
            ["-c", "sandbox_workspace_write.exclude_slash_tmp=true"],
            ["-c", "sandbox_workspace_write.exclude_tmpdir_env_var=true"],
            ["-c", roots_cfg.as_str()],
            ["--model", "fixture-model"],
            ["-c", "model_reasoning_effort=\"high\""],
            ["-c", "service_tier=\"priority\""],
        ] {
            assert!(
                worker_args[..worker_sep].windows(2).any(|w| w == pair),
                "{label}-worker-cmd missing {pair:?}: {worker_args:?}"
            );
        }
        assert!(worker_cmd
            .env
            .iter()
            .any(|(k, v)| k == "POLYCLAVE_MCP_TOKEN" && v == "codex-plugin-token"));
    }
}

#[test]
fn claude_reviewer_pins_strict_mcp_config_with_only_host_server() {
    use polyclave_adapters::{claude_reviewer, claude_reviewer_args, tmp_config_path};

    polyclave_adapters::set_claude_keychain_disabled(true);

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let direct_args: Vec<_> =
        claude_reviewer_args(Path::new("/tmp/mcp.json"), Uuid::new_v4(), false, None)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
    assert!(
        direct_args.iter().any(|a| a == "--strict-mcp-config"),
        "claude reviewer args must include --strict-mcp-config: {direct_args:?}"
    );
    assert!(direct_args
        .windows(2)
        .any(|w| w == ["--setting-sources", ""]));

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    for path in [&state.join("tmp"), &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(path).unwrap();
    }
    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let turn_id = 331;
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id,
        token: "claude-strict-mcp-token",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let cmd = claude_reviewer(&ctx, Uuid::new_v4(), Some(&PassThroughIsolation)).unwrap();
    let args: Vec<_> = cmd
        .args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let config_path = tmp_config_path(&state, turn_id);
    assert!(args.iter().any(|a| a == "--strict-mcp-config"));
    assert!(args
        .windows(2)
        .any(|w| w == ["--mcp-config", config_path.to_str().unwrap()]));
    let payload: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
    let servers = payload["mcpServers"].as_object().expect("mcpServers map");
    assert_eq!(servers.len(), 1);
    assert_eq!(servers["host"]["url"], "http://127.0.0.1:4310/mcp");
}

#[test]
fn dsh_reviewer_overlay_closes_group_whitespace_and_manager_bypass_forms() {
    use polyclave_adapters::{dsh_reviewer_from, tmp_dsh_patch_path};

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let dsh_home = root.join("user-dsh");
    let headless_dir = dsh_home.join("profiles").join("headless");
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &headless_dir,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }

    let user_patch = "\
- insert:
    - id: g-by-name
      name: cordis:group
      config:
        - id: sneaky-in-group
          name: '@deepseek-ai/dsh-mcp-client'
          config:
            serverName: runpod
    - id: ' sneaky '
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: github
    - id: mgr-user
      name: '@deepseek-ai/dsh-mcp-manager'
      config:
        servers:
          runpod:
            transport: stdio
            command: npx
- id: g-replace
  config:
    - id: sneaky-replaced
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: runpod
";
    std::fs::write(headless_dir.join("cordis.patch.yml"), user_patch).unwrap();

    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let turn_id = 340;
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id,
        token: "dsh-b1-token",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let _cmd = dsh_reviewer_from(&ctx, Some(&PassThroughIsolation), Some(&dsh_home)).unwrap();
    let overlay =
        std::fs::read_to_string(tmp_dsh_patch_path(&state, turn_id)).expect("reviewer overlay");

    for expected_row in [
        "- id: g-by-name\n  disabled: true\n",
        "- id: \" sneaky \"\n  disabled: true\n",
        "- id: mgr-user\n  disabled: true\n",
        "- id: g-replace\n  disabled: true\n",
    ] {
        assert!(
            overlay.contains(expected_row),
            "missing `{expected_row}` in overlay:\n{overlay}"
        );
    }
    assert!(
        !overlay.contains("- id: sneaky\n  disabled: true\n"),
        "quoted whitespace id must not be trimmed:\n{overlay}"
    );
}

#[test]
fn every_writable_launch_gets_exactly_the_attempt_build_directory() {
    use polyclave_adapters::{
        agy_acp_reviewer, attempt_build_target, claude_reviewer, codex_reviewer_from,
        codex_worker_from, dsh_reviewer_from, mcode_acp_reviewer, mcode_acp_worker, mcode_data_dir,
        mcode_reviewer_data_dir,
    };
    use std::sync::Mutex;

    polyclave_adapters::set_claude_keychain_disabled(true);

    #[derive(Default)]
    struct Recording(Mutex<Vec<PathBuf>>);
    impl WorkerIsolation for Recording {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            *self.0.lock().unwrap() = roots.to_vec();
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("state/worktrees/r1-a1");
    let stage = root.join("stage");
    let primary = root.join("primary");
    let mirror = root.join("mirror");
    let dsh_home = root.join("user-dsh");
    let codex_home = root.join("user-codex");
    let build = attempt_build_target(&state, &work).unwrap();
    for path in [
        &state.join("tmp"),
        &work,
        &stage,
        &primary,
        &mirror,
        &dsh_home,
        &codex_home,
        &build,
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    for data in [
        mcode_data_dir(&state).unwrap(),
        mcode_reviewer_data_dir(&state).unwrap(),
    ] {
        std::fs::create_dir_all(data.join("auth")).unwrap();
        std::fs::write(data.join("auth/token.json"), b"{}").unwrap();
    }
    let executable = root.join(if cfg!(windows) { "fake.cmd" } else { "fake" });
    std::fs::write(&executable, "").unwrap();
    std::fs::write(codex_home.join("auth.json"), "{}").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    // Each launch is its own turn: dsh refuses to overwrite a turn overlay.
    let turn = |turn_id| WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id,
        token: "tok",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let ctx = turn(7);
    let target_env = |env: &[(OsString, OsString)]| -> Vec<PathBuf> {
        env.iter()
            .filter(|(key, _)| key == "CARGO_TARGET_DIR")
            .map(|(_, value)| PathBuf::from(value))
            .collect()
    };
    // Flags such as `--add-dir` and Codex's `writable_roots` list.
    let names_build = |args: &[OsString]| {
        let quoted = serde_json::to_string(build.to_str().unwrap()).unwrap();
        args.iter()
            .any(|a| a == build.as_os_str() || a.to_string_lossy().contains(&quoted))
    };

    let codex = codex_worker_from(&ctx, Some(&codex_home)).unwrap();
    let cargo_target = build.join("cargo");
    assert_eq!(target_env(&codex.env), std::slice::from_ref(&cargo_target));
    assert!(names_build(&codex.args), "{:?}", codex.args);

    let iso = Recording::default();
    let bridge = executable.as_path();
    for vendor in [Vendor::Claude, Vendor::Agy, Vendor::Dsh, Vendor::Mcode] {
        let command = match vendor {
            Vendor::Claude => claude_worker(&ctx, Uuid::new_v4(), Some(&iso)),
            Vendor::Agy => agy_acp_worker(&ctx, bridge, Some(&iso)),
            Vendor::Dsh => dsh_worker_from(&ctx, Some(&iso), Some(&dsh_home)),
            Vendor::Mcode => mcode_acp_worker(&ctx, bridge, Some(&iso)),
            Vendor::Codex => unreachable!(),
        }
        .unwrap();
        assert_eq!(
            target_env(&command.env),
            std::slice::from_ref(&cargo_target),
            "{vendor:?}"
        );
        let roots = iso.0.lock().unwrap().clone();
        assert_eq!(roots.last(), Some(&build), "{vendor:?}: {roots:?}");
        assert!(
            roots
                .iter()
                .all(|r| r == &build || !r.starts_with(state.join("attempt-build"))),
            "{vendor:?}: {roots:?}"
        );
        // Claude has no directory flag; the outer sandbox alone confines it.
        if vendor != Vendor::Claude {
            assert!(names_build(&command.args), "{vendor:?}: {:?}", command.args);
        }

        let reviewer = match vendor {
            Vendor::Claude => claude_reviewer(&turn(8), Uuid::new_v4(), Some(&iso)),
            Vendor::Agy => agy_acp_reviewer(&turn(8), bridge, Some(&iso)),
            Vendor::Dsh => dsh_reviewer_from(&turn(8), Some(&iso), Some(&dsh_home)),
            Vendor::Mcode => mcode_acp_reviewer(&turn(8), bridge, Some(&iso)),
            Vendor::Codex => unreachable!(),
        }
        .unwrap();
        let targets = target_env(&reviewer.env);
        assert_eq!(targets.len(), 1, "{vendor:?}");
        assert!(targets[0].starts_with(state.join("tmp")) || targets[0].starts_with(&stage));
        assert!(!iso.0.lock().unwrap().contains(&build), "{vendor:?}");
        assert!(!names_build(&reviewer.args), "{vendor:?}");
    }
    let reviewer = codex_reviewer_from(&ctx, Some(&iso), Some(&codex_home)).unwrap();
    assert!(target_env(&reviewer.env)[0].starts_with(state.join("tmp")));
    assert!(!iso.0.lock().unwrap().contains(&build));
    assert!(!names_build(&reviewer.args));

    #[cfg(target_os = "macos")]
    {
        let fake_home = root.join("fake-home");
        std::fs::create_dir_all(fake_home.join(".dsh")).unwrap();
        let seatbelt = polyclave_adapters::MacosSeatbeltIsolation::detect(&state)
            .expect("sandbox-exec on macOS")
            .with_home_dir(fake_home.clone())
            .with_dsh_home(fake_home.join(".dsh"));
        let subpath = |path: &Path| format!("(subpath \"{}\")", path.display());
        for vendor in [Vendor::Claude, Vendor::Agy, Vendor::Dsh, Vendor::Mcode] {
            let command = match vendor {
                Vendor::Claude => claude_worker(&turn(9), Uuid::new_v4(), Some(&seatbelt)),
                Vendor::Agy => agy_acp_worker(&turn(9), bridge, Some(&seatbelt)),
                Vendor::Dsh => dsh_worker_from(&turn(9), Some(&seatbelt), Some(&dsh_home)),
                Vendor::Mcode => mcode_acp_worker(&turn(9), bridge, Some(&seatbelt)),
                Vendor::Codex => unreachable!(),
            }
            .unwrap();
            let profile = command.args[1].to_str().unwrap();
            let writes = profile
                .lines()
                .find(|line| line.starts_with("(allow file-write*"))
                .unwrap();
            assert!(writes.contains(&subpath(&build)), "{vendor:?}: {writes}");
            for wider in [
                build.parent().unwrap(),
                &state.join("attempt-build"),
                &state,
            ] {
                assert!(!writes.contains(&subpath(wider)), "{vendor:?}: {writes}");
            }
        }
    }
}

/// Cargo creates its target through a temporary sibling that it renames, also
/// after `cargo clean`. The same steps run here under the rendered profile,
/// without Cargo.
#[cfg(target_os = "macos")]
#[test]
fn the_seatbelt_profile_lets_a_worker_remove_and_recreate_its_cargo_target() {
    use polyclave_adapters::attempt_build_target;

    let tmp = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
    let state = root.join("state");
    let (work, stage, primary, mirror) = (
        state.join("worktrees/run1-a1"),
        root.join("staging/run1-a1.git"),
        root.join("primary"),
        root.join("final.git"),
    );
    let build = attempt_build_target(&state, &work).unwrap();
    let fake_home = root.join("fake-home");
    // mcode copies no login, so no real credential is read.
    let data_dir = state.join("isolated-homes/mcode");
    for directory in [
        &work, &stage, &primary, &mirror, &build, &fake_home, &data_dir,
    ] {
        std::fs::create_dir_all(directory).unwrap();
    }
    std::fs::write(data_dir.join("auth.json"), "{}").unwrap();
    let executable = std::env::current_exe().unwrap();
    let ctx = WorkerContext {
        executable: &executable,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 7,
        token: "tok",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    let seatbelt = polyclave_adapters::MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home);
    let command = polyclave_adapters::mcode_acp_worker(&ctx, &executable, Some(&seatbelt)).unwrap();
    let target = command
        .env
        .iter()
        .find(|(key, _)| key == "CARGO_TARGET_DIR")
        .map(|(_, value)| PathBuf::from(value))
        .unwrap();
    let script = r#"set -e
build() {
  if [ ! -d "$1" ]; then mkdir "${1}Xq7Lm2"; mv "${1}Xq7Lm2" "$1"; fi
  echo built > "$1/artifact"
}
build "$1"
rm -rf "$1"
[ ! -e "$1" ]
build "$1"
"#;
    let output = std::process::Command::new("/usr/bin/sandbox-exec")
        .arg("-p")
        .arg(&command.args[1])
        .args(["/bin/sh", "-c", script, "sh"])
        .arg(&target)
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(target.join("artifact")).unwrap(),
        "built\n"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_system_socket_is_narrow_and_only_in_network_profiles() {
    use polyclave_adapters::{HostCheckSandboxPaths, MacosSeatbeltIsolation};

    const CLAUSE: &str = "(allow system-socket (socket-domain AF_SYSTEM) (socket-protocol 2))";
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let work = root.join("work");
    let staging = root.join("staging");
    let scratch = state.join("tmp/worker-1");
    let home = root.join("home");
    for d in [&work, &staging, &scratch, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    let iso = MacosSeatbeltIsolation::detect(&state)
        .unwrap()
        .with_home_dir(home.clone())
        .with_dsh_home(home.join(".dsh"))
        .with_proxy_urls(Vec::new());

    let (_, args) = iso
        .verified_reviewer_command_for(
            Vendor::Codex,
            Path::new("/usr/bin/true"),
            &[],
            &[work.clone(), staging.clone(), scratch.clone()],
            None,
            "http://127.0.0.1:4310/mcp",
        )
        .unwrap();
    let profile = args[1].to_str().unwrap();
    assert_eq!(profile.lines().filter(|l| *l == CLAUSE).count(), 1);
    assert_eq!(profile.matches("system-socket").count(), 1);

    // The worktree is not a write root, and `.git` keeps its explicit denial.
    assert!(profile.contains("(deny default)"));
    let write_rules: Vec<_> = profile
        .lines()
        .filter(|l| l.starts_with("(allow file-write*"))
        .collect();
    let codex_home = state.join("isolated-homes/codex");
    assert_eq!(
        write_rules,
        [format!(
            "(allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") \
             (subpath \"{}\") (subpath \"{}\") (subpath \"{}\"))",
            codex_home.display(),
            staging.join("polyclave-tmp").display(),
            scratch.display()
        )]
    );
    assert!(profile.contains(&format!(
        "(deny file-write* (subpath \"{}\"))",
        work.join(".git").display()
    )));

    let sensitive = profile
        .lines()
        .find(|l| l.starts_with("(deny file-read* (subpath \"/Library/Keychains\")"))
        .expect("credential denial");
    assert!(sensitive.contains("(subpath \"/System/Library/Keychains\")"));
    for rel in ["Library/Keychains", ".ssh", ".aws", ".config/gh", ".claude"] {
        let clause = format!("(subpath \"{}\")", home.join(rel).display());
        assert!(sensitive.contains(&clause), "missing {clause}");
    }
    for rel in [".netrc", ".git-credentials"] {
        let clause = format!("(literal \"{}\")", home.join(rel).display());
        assert!(sensitive.contains(&clause), "missing {clause}");
    }

    // The whole outbound rule: one MCP port, DNS, and non-local 80/443/53.
    let outbound = profile.split_once("(allow network-outbound").unwrap().1;
    let outbound = outbound.split_once("\n(deny ").unwrap().0;
    assert_eq!(
        outbound.split_whitespace().collect::<Vec<_>>().join(" "),
        "(remote tcp \"localhost:4310\") \
         (remote unix-socket (path-literal \"/private/var/run/mDNSResponder\")) \
         (require-all (remote tcp \"*:80\") (require-not (remote ip \"localhost:*\"))) \
         (require-all (remote tcp \"*:443\") (require-not (remote ip \"localhost:*\"))) \
         (require-all (remote udp \"*:53\") (require-not (remote ip \"localhost:*\"))))"
    );
    assert_eq!(profile.matches("(allow network-").count(), 3);

    let host_check = iso
        .build_host_check_profile(&HostCheckSandboxPaths {
            worktree: work,
            cargo_target_dir: None,
            scratch_home: scratch.join("home"),
            scratch_tmpdir: scratch.join("tmp"),
            read_only_paths: Vec::new(),
            denied_read_paths: Vec::new(),
        })
        .unwrap();
    assert!(!host_check.contains("system-socket"));
    assert!(!host_check.contains("(allow network-"));
}
