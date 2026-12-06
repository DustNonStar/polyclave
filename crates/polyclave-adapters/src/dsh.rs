use crate::{
    apply_temp_dir_env, base_environment, dsh_user_home, prepare_isolated_home_from,
    prepare_staging_tmp_dir, prepare_worker_scratch_dir, push_option, roots, tmp_dsh_patch_path,
    Error, WorkerCommand, WorkerContext, WorkerIsolation,
};
use polyclave_os::{resolve_cli_binary, write_private_file};
use polyclave_proto::{AgentEvent, Vendor};
use serde_json::Value;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

fn yaml_quote(value: &str) -> Result<String, Error> {
    if value.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    serde_json::to_string(value).map_err(|_| Error::Invalid)
}

fn yaml_provider(provider: &str) -> Result<String, Error> {
    if provider.is_empty() || provider.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    if provider
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        Ok(provider.to_owned())
    } else {
        yaml_quote(provider)
    }
}

/// Splits a configured model string into `(provider, model_id)` on the first `/`.
/// Strings without `/` default to provider `deepseek-official`.
/// Returns `None` for unset, empty, whitespace-only, `"default"`, or malformed `a/` / `/b` inputs.
pub fn dsh_split_provider_model(model: &str) -> Option<(&str, &str)> {
    let trimmed = dsh_model_override(Some(model))?;
    match trimmed.split_once('/') {
        Some((provider, model_id)) => {
            let provider = provider.trim();
            let model_id = model_id.trim();
            if provider.is_empty() || model_id.is_empty() {
                None
            } else {
                Some((provider, model_id))
            }
        }
        None => Some(("deepseek-official", trimmed)),
    }
}

/// Returns `<user_dsh_home>/profiles/headless/cordis.patch.yml` if it exists as a file.
pub fn dsh_user_headless_patch_from(user_dsh_home: Option<&Path>) -> Option<PathBuf> {
    let candidate = user_dsh_home?
        .join("profiles")
        .join("headless")
        .join("cordis.patch.yml");
    candidate.is_file().then_some(candidate)
}

/// Returns the user's headless `cordis.patch.yml` from `DSH_HOME` or `~/.dsh`, if present.
pub fn dsh_user_headless_patch() -> Option<PathBuf> {
    dsh_user_headless_patch_from(dsh_user_home().as_deref())
}

/// Renders a `--patch` YAML overlay for `dsh --profile headless`.
///
/// Always re-enables the `credentials` plugin (which `headless` disables) so
/// `dsh` authenticates with the linked `.credentials.yaml` in `DSH_HOME`.
/// Optionally pins `agent-default-model` (split into `provider` + `model`) and
/// injects `mcp-polyclave` (`@deepseek-ai/dsh-mcp-client`) over `streamable-http`.
pub fn render_dsh_patch_yaml(
    mcp: Option<(&str, &str)>,
    model: Option<&str>,
) -> Result<String, Error> {
    let mut out = String::from("- id: credentials\n  disabled: false\n");
    if let Some(model) = model {
        let Some((provider, model_id)) = dsh_split_provider_model(model) else {
            return Err(Error::Invalid);
        };
        let rendered_provider = yaml_provider(provider)?;
        let quoted_model = yaml_quote(model_id)?;
        out.push_str("- id: agent-default-model\n");
        out.push_str("  config:\n");
        out.push_str(&format!("    provider: {rendered_provider}\n"));
        out.push_str(&format!("    model: {quoted_model}\n"));
    }
    if let Some((url, token)) = mcp {
        let url = url.trim();
        if url.is_empty() || token.trim().is_empty() {
            return Err(Error::Invalid);
        }
        let quoted_url = yaml_quote(url)?;
        let quoted_auth = yaml_quote(&format!("Bearer {token}"))?;
        out.push_str("- insert:\n");
        out.push_str("    - id: mcp-polyclave\n");
        out.push_str("      name: '@deepseek-ai/dsh-mcp-client'\n");
        out.push_str("      config:\n");
        out.push_str("        transport: streamable-http\n");
        out.push_str("        serverName: polyclave\n");
        out.push_str(&format!("        url: {quoted_url}\n"));
        out.push_str("        headers:\n");
        out.push_str(&format!("          Authorization: {quoted_auth}\n"));
        out.push_str("        startupTimeoutMs: 5000\n");
        out.push_str("        failOnStartupError: true\n");
    }
    Ok(out)
}

/// Arguments for `dsh --profile headless`. Launcher flags (`--profile`,
/// optional `--patch` layers) precede headless app flags.
pub fn dsh_args(roots: &[PathBuf], thread: Option<&str>) -> Vec<OsString> {
    dsh_args_with_patches(&[], roots, thread)
}

pub fn dsh_args_with_patch(
    patch: Option<&Path>,
    roots: &[PathBuf],
    thread: Option<&str>,
) -> Vec<OsString> {
    match patch {
        Some(patch) => dsh_args_with_patches(&[patch], roots, thread),
        None => dsh_args_with_patches(&[], roots, thread),
    }
}

pub fn dsh_args_with_patches(
    patches: &[&Path],
    roots: &[PathBuf],
    thread: Option<&str>,
) -> Vec<OsString> {
    let mut args = vec!["--profile".into(), "headless".into()];
    for patch in patches {
        push_option(&mut args, "--patch", patch);
    }
    args.extend(
        [
            "--json",
            "--permission-mode",
            "workspace-write",
            "--approval-policy",
            "never",
        ]
        .map(OsString::from),
    );
    for root in roots {
        push_option(&mut args, "--add-dir", root);
    }
    if let Some(thread) = thread {
        push_option(&mut args, "--session-id", thread);
    }
    args.push("-".into());
    args
}

pub fn dsh_worker(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    dsh_worker_from(ctx, isolation, dsh_user_home().as_deref())
}

/// Variant of `dsh_worker` with an explicit user `DSH_HOME` for deterministic tests.
pub fn dsh_worker_from(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
    user_dsh_home: Option<&Path>,
) -> Result<WorkerCommand, Error> {
    let isolation = isolation.ok_or(Error::IsolationUnavailable(Vendor::Dsh))?;
    let paths = roots(ctx)?;
    let staging_tmp = prepare_staging_tmp_dir(&paths[1])?;
    let yaml = render_dsh_patch_yaml(
        Some((ctx.mcp_url, ctx.token)),
        dsh_model_override(ctx.model),
    )?;
    let executable = resolve_cli_binary(ctx.executable)?;
    let scratch = prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let patch = tmp_dsh_patch_path(ctx.state_dir, ctx.turn_id);
    // The user's own headless profile layer (model and provider definitions,
    // key names only) goes before Polyclave's overlay, so the overlay wins.
    let user_patch = dsh_user_headless_patch_from(user_dsh_home);
    let mut patches: Vec<&Path> = Vec::new();
    if let Some(ref user_patch) = user_patch {
        patches.push(user_patch.as_path());
    }
    patches.push(&patch);
    let dsh_roots = [paths[0].clone(), staging_tmp];
    let args = dsh_args_with_patches(&patches, &dsh_roots, ctx.thread);
    let isolation_roots = [paths[0].clone(), paths[1].clone(), scratch.clone()];
    let (executable, args) = isolation.verified_worker_command_for(
        Vendor::Dsh,
        &executable,
        &args,
        &isolation_roots,
        Some(&patch),
        ctx.mcp_url,
    )?;
    let isolated_home = prepare_isolated_home_from(ctx.state_dir, Vendor::Dsh, user_dsh_home)?;
    // Only write the token-bearing overlay once the run can actually start.
    write_private_file(&patch, yaml.as_bytes())?;
    let mut env = base_environment();
    apply_temp_dir_env(&scratch, &mut env, &[])?;
    env.push(("DSH_HOME".into(), isolated_home.into_os_string()));
    // `dsh` authenticates MCP through the overlay's Authorization header, so the
    // token never reaches the environment of the tools it runs.
    env.push(("DSH_PERMISSION_MODE".into(), "workspace-write".into()));
    Ok(WorkerCommand {
        executable,
        args,
        env,
        cwd: paths[0].clone(),
    })
}

/// A `dsh` `final` event completes successfully only when `reason` is an object
/// whose `kind` is exactly `completed`. `reason: null`, a missing reason, a
/// string reason, an error kind and any unknown kind all fail closed.
pub fn dsh_final_completed(final_event: &Value) -> bool {
    final_event
        .get("reason")
        .and_then(|reason| reason.get("kind"))
        .and_then(Value::as_str)
        == Some("completed")
}

/// The failure detail a `dsh` `final` event carries: `reason.error.message`
/// first, then the event's `text`.
pub fn dsh_final_failure_text(final_event: &Value) -> Option<&str> {
    final_event
        .get("reason")
        .and_then(|reason| reason.get("error"))
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
        .or_else(|| final_event.get("text").and_then(Value::as_str))
}

/// The model to pin in the overlay: `None` for an unset, empty, whitespace-only
/// or `"default"` model, matching the Hub and reviewer paths.
pub fn dsh_model_override(model: Option<&str>) -> Option<&str> {
    model
        .map(str::trim)
        .filter(|model| !model.is_empty() && *model != "default")
}

pub fn parse_dsh(line: &str) -> Option<AgentEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        // Real `dsh --profile headless --json` events (@deepseek-ai/dsh-headless/lib/json-stream)
        "session" => {
            let id = v["sessionId"]
                .as_str()
                .or_else(|| v["session_id"].as_str())?;
            (!id.is_empty()).then(|| AgentEvent::Session { id: id.into() })
        }
        "thinking" => {
            let text = v["text"].as_str()?.to_owned();
            (!text.is_empty()).then_some(AgentEvent::ReasoningDelta { text })
        }
        "text" => {
            let text = v["text"].as_str()?.to_owned();
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "final" => Some(AgentEvent::Finished {
            success: dsh_final_completed(&v),
        }),
        "error" => Some(AgentEvent::Finished { success: false }),
        // Compatibility events
        "session.started" | "init" => Some(AgentEvent::Session {
            id: v["session_id"].as_str()?.into(),
        }),
        "thread.started" => Some(AgentEvent::Session {
            id: v["thread_id"].as_str()?.into(),
        }),
        "item.completed" => {
            let item = &v["item"];
            let text = item["text"].as_str()?.to_owned();
            if text.is_empty() {
                return None;
            }
            match item["type"].as_str()? {
                "agent_message" | "message" | "assistant_message" => {
                    Some(AgentEvent::TextDelta { text })
                }
                "reasoning" | "thinking" => Some(AgentEvent::ReasoningDelta { text }),
                _ => None,
            }
        }
        "message.delta" | "text.delta" => {
            let text = v["delta"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "reasoning.delta" | "thinking.delta" => {
            let text = v["delta"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::ReasoningDelta { text })
        }
        "assistant" => {
            let text = v["content"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "turn.completed" | "run.completed" => Some(AgentEvent::Finished { success: true }),
        "turn.failed" | "run.failed" => Some(AgentEvent::Finished { success: false }),
        "result" => {
            let is_error = v["is_error"]
                .as_bool()
                .or_else(|| v["status"].as_str().map(|s| s != "success"))
                .unwrap_or(false);
            Some(AgentEvent::Finished { success: !is_error })
        }
        _ => None,
    }
}
