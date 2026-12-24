use crate::{
    apply_reviewer_build_env, apply_temp_dir_env, base_environment, prepare_isolated_home_from,
    prepare_staging_tmp_dir, prepare_worker_scratch_dir, push_option, roots, Error, WorkerCommand,
    WorkerContext, WorkerIsolation,
};
use polyclave_os::{create_private_dir, resolve_cli_binary};
use polyclave_proto::{AgentEvent, ReasoningEffort, Vendor, CODEX_SERVICE_TIERS};
use serde_json::Value;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

// Source: user codex config, 2026-12-08.

/// Disable Codex's local and remote plugin discovery so bundled `.mcp.json`
/// servers cannot enter Polyclave Runs through default plugin loading.
/// `features.plugins` is registered as `Stage::Stable` default-on in
/// `openai/codex` `codex-rs/features/src/lib.rs`; `features.remote_plugin`
/// disables remote plugin discovery alongside it.
const CODEX_PLUGIN_DISABLE_CONFIG: [&str; 2] =
    ["features.plugins=false", "features.remote_plugin=false"];

/// Variables that name a CA bundle file, in the order Codex should prefer them.
/// Codex itself reads `CODEX_CA_CERTIFICATE`, then `SSL_CERT_FILE`
/// (<https://developers.openai.com/codex/environment-variables>). The others are
/// common host settings.
const CA_FILE_VARS: [&str; 5] = [
    "CODEX_CA_CERTIFICATE",
    "CODEX_CA_CERTIFICATES",
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
];

/// Public CA bundles, used when the host selects none. All hold public
/// certificates only and are readable under the Reviewer's Seatbelt profile.
const PUBLIC_CA_BUNDLES: [&str; 4] = [
    "/etc/ssl/cert.pem",
    "/opt/homebrew/etc/openssl@3/cert.pem",
    "/usr/local/etc/openssl@3/cert.pem",
    "/etc/ssl/certs/ca-certificates.crt",
];

/// An absolute path to a non-empty regular file (links followed) that opens.
/// The type is checked before opening, so a FIFO cannot block the launch.
fn readable_ca_file(path: &Path) -> bool {
    path.is_absolute()
        && path
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        && std::fs::File::open(path).is_ok()
}

/// CA variables for a Codex Reviewer. Its Seatbelt profile denies the keychains
/// that native trust loading reads, so Codex needs a bundle file instead.
///
/// Usable host settings are forwarded unchanged; unusable ones are dropped. When
/// none of them is a file variable Codex reads, `SSL_CERT_FILE` repeats the
/// host's other bundle file, or names a public bundle if the host chose nothing.
fn reviewer_ca_env(
    getenv: impl Fn(&str) -> Option<OsString>,
    public_bundles: &[&Path],
) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = CA_FILE_VARS
        .iter()
        .filter_map(|key| Some((OsString::from(key), getenv(key)?)))
        .filter(|(_, value)| readable_ca_file(Path::new(value)))
        .collect();
    let codex_reads_one = env
        .iter()
        .any(|(key, _)| key == "CODEX_CA_CERTIFICATE" || key == "SSL_CERT_FILE");
    let host_file = env.first().map(|(_, value)| value.clone());
    let host_dir = getenv("SSL_CERT_DIR").filter(|dir| {
        let dir = Path::new(dir);
        dir.is_absolute() && dir.read_dir().is_ok()
    });
    if !codex_reads_one {
        let selected = host_file.or_else(|| {
            if host_dir.is_some() {
                return None;
            }
            public_bundles
                .iter()
                .find(|path| readable_ca_file(path))
                .map(|path| path.as_os_str().to_owned())
        });
        env.extend(selected.map(|path| ("SSL_CERT_FILE".into(), path)));
    }
    env.extend(host_dir.map(|dir| ("SSL_CERT_DIR".into(), dir)));
    env
}

pub fn codex_args(
    roots: &[PathBuf],
    url: &str,
    model: Option<&str>,
    thread: Option<&str>,
) -> Result<Vec<OsString>, Error> {
    codex_args_with_effort(roots, url, model, thread, None, None)
}

pub fn codex_reviewer_args(
    url: &str,
    model: Option<&str>,
    thread: Option<&str>,
) -> Result<Vec<OsString>, Error> {
    codex_reviewer_args_with_effort(url, model, thread, None, None)
}

pub fn codex_effort_args(effort: ReasoningEffort) -> [OsString; 2] {
    let level = crate::effort_level(match effort {
        ReasoningEffort::Max => ReasoningEffort::Xhigh,
        effort => effort,
    });
    [
        "-c".into(),
        format!(r#"model_reasoning_effort="{level}""#).into(),
    ]
}

fn codex_args_with_effort(
    roots: &[PathBuf],
    url: &str,
    model: Option<&str>,
    thread: Option<&str>,
    effort: Option<ReasoningEffort>,
    service_tier: Option<&str>,
) -> Result<Vec<OsString>, Error> {
    let mut args = vec!["exec".into()];
    if thread.is_some() {
        args.push("resume".into());
    }
    args.extend(["--json", "--skip-git-repo-check"].map(OsString::from));
    for conf in [
        "approval_policy=\"never\"",
        "sandbox_mode=\"workspace-write\"",
        "sandbox_workspace_write.network_access=false",
        "sandbox_workspace_write.exclude_slash_tmp=true",
        "sandbox_workspace_write.exclude_tmpdir_env_var=true",
        CODEX_PLUGIN_DISABLE_CONFIG[0],
        CODEX_PLUGIN_DISABLE_CONFIG[1],
        "mcp_servers.host.bearer_token_env_var=\"POLYCLAVE_MCP_TOKEN\"",
        "mcp_servers.host.default_tools_approval_mode=\"approve\"",
    ] {
        push_option(&mut args, "-c", conf);
    }
    push_option(
        &mut args,
        "-c",
        format!(
            "mcp_servers.host.url={}",
            serde_json::to_string(url).map_err(|_| Error::Invalid)?
        ),
    );
    let roots: Option<Vec<_>> = roots.iter().map(|r| r.to_str()).collect();
    push_option(
        &mut args,
        "-c",
        format!(
            "sandbox_workspace_write.writable_roots={}",
            serde_json::to_string(&roots.ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?
        ),
    );
    if let Some(model) = model {
        push_option(&mut args, "--model", model);
    }
    args.extend(effort.into_iter().flat_map(codex_effort_args));
    if let Some(tier) = service_tier {
        if !CODEX_SERVICE_TIERS.contains(&tier) {
            return Err(Error::Invalid);
        }
        push_option(&mut args, "-c", format!("service_tier=\"{tier}\""));
    }
    args.push("--".into());
    if let Some(thread) = thread {
        args.push(thread.into());
    }
    args.push("-".into());
    Ok(args)
}

/// Builds `codex exec` arguments for a `review_only` Run.
///
/// Keeps `sandbox_mode="read-only"` so the worktree and `.git` remain unwritable
/// even when no external isolation backend is active (`Vendor::Codex` has
/// `requires_external_isolation: false`). Legacy `sandbox_mode="workspace-write"`
/// always makes `cwd` (the worktree) writable and has no option to keep `cwd`
/// read-only; Codex's beta `default_permissions`/`[permissions.*]` profiles do
/// not compose with `sandbox_mode` (falling back to legacy mode if any loaded
/// config sets `sandbox_mode`) and are not verified across installed CLIs.
///
/// Also disables Codex's local and remote plugin discovery
/// (`features.plugins=false` and `features.remote_plugin=false`) because
/// plugins under `$CODEX_HOME/plugins/` or remote discovery can bundle
/// `.mcp.json` MCP servers.
fn codex_reviewer_args_with_effort(
    url: &str,
    model: Option<&str>,
    thread: Option<&str>,
    effort: Option<ReasoningEffort>,
    service_tier: Option<&str>,
) -> Result<Vec<OsString>, Error> {
    let mut args = vec!["exec".into()];
    if thread.is_some() {
        args.push("resume".into());
    }
    args.extend(["--json", "--skip-git-repo-check"].map(OsString::from));
    for conf in [
        "approval_policy=\"never\"",
        "sandbox_mode=\"read-only\"",
        CODEX_PLUGIN_DISABLE_CONFIG[0],
        CODEX_PLUGIN_DISABLE_CONFIG[1],
        "mcp_servers.host.bearer_token_env_var=\"POLYCLAVE_MCP_TOKEN\"",
        "mcp_servers.host.default_tools_approval_mode=\"approve\"",
    ] {
        push_option(&mut args, "-c", conf);
    }
    push_option(
        &mut args,
        "-c",
        format!(
            "mcp_servers.host.url={}",
            serde_json::to_string(url).map_err(|_| Error::Invalid)?
        ),
    );
    if let Some(model) = model {
        push_option(&mut args, "--model", model);
    }
    args.extend(effort.into_iter().flat_map(codex_effort_args));
    if let Some(tier) = service_tier {
        if !CODEX_SERVICE_TIERS.contains(&tier) {
            return Err(Error::Invalid);
        }
        push_option(&mut args, "-c", format!("service_tier=\"{tier}\""));
    }
    args.push("--".into());
    if let Some(thread) = thread {
        args.push(thread.into());
    }
    args.push("-".into());
    Ok(args)
}

pub fn codex_reviewer(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    codex_reviewer_from(
        ctx,
        isolation,
        crate::default_vendor_source(Vendor::Codex).as_deref(),
    )
}

/// Variant of [`codex_reviewer`] with an explicit user `CODEX_HOME` for deterministic tests.
pub fn codex_reviewer_from(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
    user_codex_home: Option<&Path>,
) -> Result<WorkerCommand, Error> {
    let paths = roots(ctx)?;
    let _staging_tmp = prepare_staging_tmp_dir(&paths[1])?;
    let scratch = prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let executable = resolve_cli_binary(ctx.executable)?;
    let args = codex_reviewer_args_with_effort(
        ctx.mcp_url,
        ctx.model,
        ctx.thread,
        ctx.reasoning_effort,
        ctx.codex_service_tier.as_deref(),
    )?;
    let (executable, args) = match isolation {
        Some(isolation) => isolation.verified_reviewer_command_for(
            Vendor::Codex,
            &executable,
            &args,
            &[paths[0].clone(), paths[1].clone(), scratch.clone()],
            None,
            ctx.mcp_url,
        )?,
        None => (executable, args),
    };
    let mut env = base_environment();
    apply_temp_dir_env(&scratch, &mut env, &[])?;
    apply_reviewer_build_env(&scratch, &mut env)?;
    env.extend(reviewer_ca_env(
        |key| std::env::var_os(key),
        &PUBLIC_CA_BUNDLES.map(Path::new),
    ));
    let isolated_home = prepare_isolated_home_from(ctx.state_dir, Vendor::Codex, user_codex_home)?;
    env.push(("CODEX_HOME".into(), isolated_home.into_os_string()));
    env.push(("POLYCLAVE_MCP_TOKEN".into(), ctx.token.into()));
    Ok(WorkerCommand {
        executable,
        args,
        env,
        cwd: paths[0].clone(),
    })
}

pub fn codex_worker(ctx: &WorkerContext<'_>) -> Result<WorkerCommand, Error> {
    codex_worker_from(ctx, crate::default_vendor_source(Vendor::Codex).as_deref())
}

/// Variant of [`codex_worker`] with an explicit user `CODEX_HOME` for deterministic tests.
pub fn codex_worker_from(
    ctx: &WorkerContext<'_>,
    user_codex_home: Option<&Path>,
) -> Result<WorkerCommand, Error> {
    let paths = roots(ctx)?;
    let temp = paths[1].join("polyclave-tmp");
    match create_private_dir(&temp) {
        Ok(()) => {}
        Err(error)
            if error.kind() == std::io::ErrorKind::AlreadyExists
                && temp.symlink_metadata()?.file_type().is_dir() => {}
        Err(error) => return Err(error.into()),
    }
    let mut env = base_environment();
    env.retain(|(key, _)| key != "TMPDIR" && key != "TMP" && key != "TEMP");
    for key in ["TMPDIR", "TMP", "TEMP"] {
        env.push((key.into(), temp.as_os_str().to_owned()));
    }
    let isolated_home = prepare_isolated_home_from(ctx.state_dir, Vendor::Codex, user_codex_home)?;
    env.push(("CODEX_HOME".into(), isolated_home.into_os_string()));
    env.push(("POLYCLAVE_MCP_TOKEN".into(), ctx.token.into()));
    let build = crate::prepared_build_target(ctx.state_dir, &paths[0]);
    crate::apply_worker_build_env(build.as_deref(), &mut env);
    let mut writable = vec![paths[0].clone(), temp];
    writable.extend(build);
    Ok(WorkerCommand {
        executable: resolve_cli_binary(ctx.executable)?,
        args: codex_args_with_effort(
            &writable,
            ctx.mcp_url,
            ctx.model,
            ctx.thread,
            ctx.reasoning_effort,
            ctx.codex_service_tier.as_deref(),
        )?,
        env,
        cwd: paths[0].clone(),
    })
}

pub fn parse_codex(line: &str) -> Option<AgentEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "thread.started" => Some(AgentEvent::Session {
            id: v["thread_id"].as_str()?.into(),
        }),
        "item.completed" => {
            let item = &v["item"];
            let text = item["text"].as_str()?.to_owned();
            match item["type"].as_str()? {
                "agent_message" => Some(AgentEvent::TextDelta { text }),
                "reasoning" => Some(AgentEvent::ReasoningDelta { text }),
                _ => None,
            }
        }
        "turn.completed" => Some(AgentEvent::Finished { success: true }),
        "turn.failed" => Some(AgentEvent::Finished { success: false }),
        _ => None,
    }
}

#[cfg(test)]
mod tier_tests {
    use super::*;

    #[test]
    fn optional_tier_is_an_exact_config_pair() {
        for tier in [None, Some("priority")] {
            let args = codex_args_with_effort(&[], "http://127.0.0.1/mcp", None, None, None, tier)
                .unwrap();
            let matches: Vec<_> = args
                .windows(2)
                .filter(|pair| pair[1].to_string_lossy().starts_with("service_tier="))
                .collect();
            if tier.is_some() {
                assert_eq!(matches.len(), 1);
                assert_eq!(matches[0], ["-c", "service_tier=\"priority\""]);
            } else {
                assert!(matches.is_empty());
            }
        }
    }

    #[test]
    fn four_codex_launch_modes_disable_plugins_without_losing_controls() {
        let roots = [PathBuf::from("worktree"), PathBuf::from("staging")];
        for (label, reviewer, thread) in [
            ("fresh-worker", false, None),
            ("resumed-worker", false, Some("fixture-thread")),
            ("fresh-reviewer", true, None),
            ("resumed-reviewer", true, Some("fixture-thread")),
        ] {
            let raw = if reviewer {
                codex_reviewer_args_with_effort(
                    "http://127.0.0.1:4310/mcp",
                    Some("fixture-model"),
                    thread,
                    Some(ReasoningEffort::High),
                    Some("priority"),
                )
            } else {
                codex_args_with_effort(
                    &roots,
                    "http://127.0.0.1:4310/mcp",
                    Some("fixture-model"),
                    thread,
                    Some(ReasoningEffort::High),
                    Some("priority"),
                )
            }
            .unwrap();
            let args: Vec<_> = raw
                .iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect();
            let sep = args.iter().position(|a| a == "--").unwrap();
            let before = &args[..sep];
            let after = &args[sep + 1..];
            let expected_head: Vec<&str> = if thread.is_some() {
                vec!["exec", "resume"]
            } else {
                vec!["exec"]
            };
            assert_eq!(
                &args[..expected_head.len()],
                expected_head.as_slice(),
                "{label}"
            );
            let expected_after: Vec<&str> = match thread {
                Some(t) => vec![t, "-"],
                None => vec!["-"],
            };
            assert_eq!(
                after.iter().map(String::as_str).collect::<Vec<_>>(),
                expected_after,
                "{label}"
            );
            for required in CODEX_PLUGIN_DISABLE_CONFIG {
                assert_eq!(
                    before.windows(2).filter(|w| *w == ["-c", required]).count(),
                    1,
                    "{label}: {args:?}"
                );
            }
            let plugin_args: Vec<_> = args
                .iter()
                .filter(|a| a.contains("features.plugins") || a.contains("features.remote_plugin"))
                .collect();
            assert_eq!(plugin_args.len(), 2, "{label}: {plugin_args:?}");
            for pair in [
                ["-c", "approval_policy=\"never\""],
                [
                    "-c",
                    "mcp_servers.host.bearer_token_env_var=\"POLYCLAVE_MCP_TOKEN\"",
                ],
                [
                    "-c",
                    "mcp_servers.host.default_tools_approval_mode=\"approve\"",
                ],
                ["-c", "mcp_servers.host.url=\"http://127.0.0.1:4310/mcp\""],
                ["--model", "fixture-model"],
                ["-c", "model_reasoning_effort=\"high\""],
                ["-c", "service_tier=\"priority\""],
            ] {
                assert!(
                    before.windows(2).any(|w| w == pair),
                    "{label}: missing {pair:?}"
                );
            }
            if reviewer {
                assert!(before
                    .windows(2)
                    .any(|w| w == ["-c", "sandbox_mode=\"read-only\""]));
                assert!(!args.iter().any(|a| a.contains("workspace-write")
                    || a.contains("sandbox_workspace_write")
                    || a.contains("danger-full-access")
                    || a.contains("default_permissions")));
            } else {
                for pair in [
                    ["-c", "sandbox_mode=\"workspace-write\""],
                    ["-c", "sandbox_workspace_write.network_access=false"],
                    ["-c", "sandbox_workspace_write.exclude_slash_tmp=true"],
                    ["-c", "sandbox_workspace_write.exclude_tmpdir_env_var=true"],
                    [
                        "-c",
                        "sandbox_workspace_write.writable_roots=[\"worktree\",\"staging\"]",
                    ],
                ] {
                    assert!(
                        before.windows(2).any(|w| w == pair),
                        "{label}: missing {pair:?}"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod ca_tests {
    use super::*;

    fn select(host: &[(&str, &Path)], public: &[&Path]) -> Vec<(String, PathBuf)> {
        reviewer_ca_env(
            |key| {
                host.iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, path)| path.as_os_str().to_owned())
            },
            public,
        )
        .into_iter()
        .map(|(key, value)| (key.into_string().unwrap(), value.into()))
        .collect()
    }

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let public = dir.path().join("public.pem");
        let custom = dir.path().join("custom.pem");
        std::fs::write(&public, "synthetic public bundle").unwrap();
        std::fs::write(&custom, "synthetic custom bundle").unwrap();
        (dir, public, custom)
    }

    #[test]
    fn without_a_host_override_the_first_readable_public_bundle_is_selected() {
        let (dir, public, custom) = fixture();
        let missing = dir.path().join("missing.pem");
        let empty = dir.path().join("empty.pem");
        std::fs::write(&empty, "").unwrap();
        assert_eq!(
            select(&[], &[&missing, dir.path(), &empty, &public, &custom]),
            [("SSL_CERT_FILE".to_owned(), public)]
        );
        assert!(select(&[], &[&missing, dir.path()]).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn linked_bundles_are_accepted_and_unreadable_ones_skipped() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let (dir, public, custom) = fixture();
        let link = dir.path().join("link.pem");
        let dangling = dir.path().join("dangling.pem");
        symlink(&public, &link).unwrap();
        symlink(dir.path().join("gone"), &dangling).unwrap();
        std::fs::set_permissions(&custom, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root can open any mode, so only a real refusal is meaningful.
        if std::fs::File::open(&custom).is_err() {
            assert_eq!(
                select(&[("SSL_CERT_FILE", &custom)], &[&custom, &dangling, &link]),
                [("SSL_CERT_FILE".to_owned(), link)]
            );
        }
    }

    #[test]
    fn overrides_codex_reads_are_forwarded_without_a_second_choice() {
        let (_dir, public, custom) = fixture();
        for key in ["CODEX_CA_CERTIFICATE", "SSL_CERT_FILE"] {
            assert_eq!(
                select(&[(key, &custom)], &[&public]),
                [(key.to_owned(), custom.clone())]
            );
        }
    }

    #[test]
    fn other_host_bundles_are_forwarded_and_named_for_codex() {
        let (_dir, public, custom) = fixture();
        for key in [
            "CODEX_CA_CERTIFICATES",
            "REQUESTS_CA_BUNDLE",
            "CURL_CA_BUNDLE",
        ] {
            assert_eq!(
                select(&[(key, &custom)], &[&public]),
                [
                    (key.to_owned(), custom.clone()),
                    ("SSL_CERT_FILE".to_owned(), custom.clone())
                ]
            );
        }
    }

    #[test]
    fn a_host_certificate_directory_is_preserved() {
        let (dir, public, _) = fixture();
        assert_eq!(
            select(&[("SSL_CERT_DIR", dir.path())], &[&public]),
            [("SSL_CERT_DIR".to_owned(), dir.path().to_owned())]
        );
    }

    #[test]
    fn unusable_overrides_fall_back_to_a_public_bundle() {
        let (dir, public, _) = fixture();
        let missing = dir.path().join("missing");
        for key in CA_FILE_VARS.into_iter().chain(["SSL_CERT_DIR"]) {
            for bad in [missing.as_path(), Path::new(""), Path::new("relative.pem")] {
                assert_eq!(
                    select(&[(key, bad)], &[&public]),
                    [("SSL_CERT_FILE".to_owned(), public.clone())],
                    "{key}={}",
                    bad.display()
                );
            }
        }
    }
}
