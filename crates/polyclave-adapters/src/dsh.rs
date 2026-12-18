use crate::{
    apply_reviewer_build_env, apply_temp_dir_env, base_environment, dsh_user_home, effort_level,
    prepare_isolated_home_from, prepare_staging_tmp_dir, prepare_worker_scratch_dir, push_option,
    roots, tmp_dsh_patch_path, Error, WorkerCommand, WorkerContext, WorkerIsolation,
};
use polyclave_os::{resolve_cli_binary, write_private_file};
use polyclave_proto::{AgentEvent, ReasoningEffort, Vendor};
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct DshModelSelection {
    provider: String,
    model: String,
    reasoning_effort: Option<String>,
}

enum DshModelPatch {
    NotTarget,
    NoConfig,
    Config(Option<DshModelSelection>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ExistingDshSelection {
    Absent,
    Resolved(DshModelSelection),
    Unresolved,
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b' ').count()
}

fn top_level_item_content(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('-')?;
    match rest.chars().next() {
        Some(ch) if ch.is_whitespace() || ch == '{' => Some(rest.trim_start()),
        _ => None,
    }
}

fn strip_yaml_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    let mut quote = None;
    let mut escaped = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(open) = quote {
            if open == b'"' && escaped {
                escaped = false;
            } else if open == b'"' && byte == b'\\' {
                escaped = true;
            } else if byte == open {
                if open == b'\'' && index + 1 < bytes.len() && bytes[index + 1] == b'\'' {
                    index += 2;
                    continue;
                }
                quote = None;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
        } else if byte == b'#' && (index == 0 || bytes[index - 1].is_ascii_whitespace()) {
            return &raw[..index];
        }
        index += 1;
    }
    raw
}

fn parse_yaml_scalar(raw: &str) -> Option<String> {
    let raw = strip_yaml_comment(raw).trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('"') {
        let value: String = serde_json::from_str(raw).ok()?;
        return (!value.is_empty()).then_some(value);
    }
    if raw.starts_with('\'') {
        let inner = raw.strip_prefix('\'')?.strip_suffix('\'')?;
        let value = inner.replace("''", "'");
        return (!value.is_empty()).then_some(value);
    }
    if matches!(
        raw.chars().next(),
        Some('{' | '[' | '&' | '*' | '!' | '|' | '>')
    ) {
        return None;
    }
    (!raw.is_empty()).then(|| raw.to_owned())
}

fn split_flow_mapping(raw: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in raw.char_indices() {
        if let Some(open) = quote {
            if open == '"' && escaped {
                escaped = false;
            } else if open == '"' && ch == '\\' {
                escaped = true;
            } else if ch == open {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == ',' {
            parts.push(&raw[start..index]);
            start = index + 1;
        }
    }
    parts.push(&raw[start..]);
    parts
}

fn fill_model_field(
    provider: &mut Option<String>,
    model: &mut Option<String>,
    reasoning_effort: &mut Option<String>,
    content: &str,
) -> bool {
    if let Some(value) = content.strip_prefix("provider:") {
        let Some(value) = parse_yaml_scalar(value) else {
            return false;
        };
        *provider = Some(value);
    } else if let Some(value) = content.strip_prefix("model:") {
        let Some(value) = parse_yaml_scalar(value) else {
            return false;
        };
        *model = Some(value);
    } else if let Some(value) = content.strip_prefix("reasoningEffort:") {
        let Some(value) = parse_yaml_scalar(value) else {
            return false;
        };
        *reasoning_effort = Some(value);
    }
    true
}

fn parse_agent_default_model_patch(block: &[&str]) -> DshModelPatch {
    let Some(first) = block.first() else {
        return DshModelPatch::NotTarget;
    };
    let Some(first_content) = top_level_item_content(first.trim_end_matches('\r')) else {
        return DshModelPatch::NotTarget;
    };
    if first_content.starts_with('{') {
        return if first_content.contains("agent-default-model") {
            DshModelPatch::Config(None)
        } else {
            DshModelPatch::NotTarget
        };
    }
    let mut id = None;
    let mut config = None;
    for (index, raw_line) in block.iter().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        let (indent, content) = if index == 0 {
            (2, first_content)
        } else {
            let indent = leading_spaces(line);
            (indent, &line[indent..])
        };
        if indent != 2 || content.trim().is_empty() || content.trim_start().starts_with('#') {
            continue;
        }
        if let Some(value) = content.strip_prefix("id:") {
            id = parse_yaml_scalar(value);
        } else if let Some(value) = content.strip_prefix("config:") {
            config = Some((index, value));
        }
    }
    if id.as_deref() != Some("agent-default-model") {
        return DshModelPatch::NotTarget;
    }
    let Some((config_index, inline)) = config else {
        return DshModelPatch::NoConfig;
    };
    let inline = strip_yaml_comment(inline).trim();
    if matches!(inline, "null" | "~") {
        return DshModelPatch::Config(None);
    }

    let mut provider = None;
    let mut model = None;
    let mut reasoning_effort = None;
    let mut unresolved = false;
    if !inline.is_empty() {
        if inline == "{}" {
            return DshModelPatch::Config(None);
        }
        let Some(inner) = inline.strip_prefix('{').and_then(|v| v.strip_suffix('}')) else {
            // YAML expressions and other dynamic config values are left to the
            // user's layer; this best-effort reader only restates literal data.
            return DshModelPatch::Config(None);
        };
        for entry in split_flow_mapping(inner) {
            let Some((key, value)) = entry.split_once(':') else {
                continue;
            };
            unresolved |= !fill_model_field(
                &mut provider,
                &mut model,
                &mut reasoning_effort,
                &format!("{}:{value}", key.trim()),
            );
        }
    } else {
        for raw_line in &block[config_index + 1..] {
            let line = raw_line.trim_end_matches('\r');
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let indent = leading_spaces(line);
            if indent <= 2 {
                break;
            }
            if indent != 4 {
                continue;
            }
            unresolved |= !fill_model_field(
                &mut provider,
                &mut model,
                &mut reasoning_effort,
                &line[indent..],
            );
        }
    }
    let selection = (!unresolved).then_some(()).and_then(|_| {
        provider
            .zip(model)
            .map(|(provider, model)| DshModelSelection {
                provider,
                model,
                reasoning_effort,
            })
    });
    DshModelPatch::Config(selection)
}

fn parse_existing_dsh_model_selection(raw: &str) -> ExistingDshSelection {
    let lines: Vec<&str> = raw.lines().collect();
    let mut current = ExistingDshSelection::Absent;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index].trim_end_matches('\r');
        if top_level_item_content(line).is_none() {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < lines.len() {
            let next = lines[index].trim_end_matches('\r');
            if top_level_item_content(next).is_some() || next == "---" || next == "..." {
                break;
            }
            index += 1;
        }
        match parse_agent_default_model_patch(&lines[start..index]) {
            DshModelPatch::NotTarget | DshModelPatch::NoConfig => {}
            DshModelPatch::Config(Some(selection)) => {
                current = ExistingDshSelection::Resolved(selection)
            }
            DshModelPatch::Config(None) => current = ExistingDshSelection::Unresolved,
        }
    }
    current
}

fn preserved_dsh_reasoning_effort(selection: &DshModelSelection) -> Result<Option<String>, Error> {
    let Some(raw) = selection.reasoning_effort.as_deref() else {
        return Ok(None);
    };
    let effort = raw.trim();
    if effort.is_empty() {
        return Err(Error::Invalid);
    }
    if is_native_deepseek_provider(&selection.provider) {
        if matches!(effort, "off" | "low" | "high" | "max") {
            return Ok(Some(effort.to_owned()));
        }
        return Err(Error::UnsupportedReasoningEffort {
            model: format!("{}/{}", selection.provider, selection.model),
            requested: effort.to_owned(),
        });
    }
    if effort.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    Ok(Some(effort.to_owned()))
}

fn is_native_deepseek_provider(provider: &str) -> bool {
    matches!(provider, "deepseek-official" | "deepseek-account")
}

fn dsh_effort_level(
    provider: &str,
    model: &str,
    effort: ReasoningEffort,
) -> Result<&'static str, Error> {
    let level = effort_level(effort);
    if is_native_deepseek_provider(provider) {
        match effort {
            ReasoningEffort::Low | ReasoningEffort::High | ReasoningEffort::Max => Ok(level),
            ReasoningEffort::Medium | ReasoningEffort::Xhigh => {
                Err(Error::UnsupportedReasoningEffort {
                    model: format!("{provider}/{model}"),
                    requested: level.to_owned(),
                })
            }
        }
    } else {
        Ok(level)
    }
}

fn yaml_effort(value: &str) -> Result<String, Error> {
    if !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        Ok(value.to_owned())
    } else {
        yaml_quote(value)
    }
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
    render_dsh_patch_yaml_for_profile(mcp, model, None, None)
}

/// Renders the overlay while carrying an explicit Polyclave reasoning effort.
///
/// DeepSeek's installed adapter accepts `off`, `low`, `high`, and `max`; the
/// Polyclave request enum exposes `low`, `high`, and `max` without downgrading
/// `medium` or `xhigh`. Unspecified effort leaves the field out so the native
/// default remains in force.
pub fn render_dsh_patch_yaml_with_effort(
    mcp: Option<(&str, &str)>,
    model: Option<&str>,
    reasoning_effort: Option<ReasoningEffort>,
) -> Result<String, Error> {
    render_dsh_patch_yaml_for_profile(mcp, model, reasoning_effort, None)
}

/// Profile-aware overlay renderer. DSH replaces a patched row's `config`
/// wholesale, so when a requested model is restated the renderer copies a
/// literal reasoning effort from the user's earlier headless patch only when
/// it belongs to the same provider. An unsupported stored DeepSeek level or an
/// unresolved dynamic config fails closed instead of being dropped. Other rows
/// (provider catalogs, MCP services, plugins) stay untouched in the user's
/// file and earlier layer.
pub fn render_dsh_patch_yaml_for_profile(
    mcp: Option<(&str, &str)>,
    model: Option<&str>,
    reasoning_effort: Option<ReasoningEffort>,
    user_patch: Option<&Path>,
) -> Result<String, Error> {
    let mut out = String::from("- id: credentials\n  disabled: false\n");
    let existing = match user_patch {
        None => ExistingDshSelection::Absent,
        Some(path) => match std::fs::read_to_string(path) {
            Ok(raw) => parse_existing_dsh_model_selection(&raw),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                ExistingDshSelection::Absent
            }
            Err(_) => return Err(Error::DshProfileUnreadable),
        },
    };
    let requested = if let Some(model) = model {
        let Some((provider, model_id)) = dsh_split_provider_model(model) else {
            return Err(Error::Invalid);
        };
        Some((provider.to_owned(), model_id.to_owned()))
    } else if reasoning_effort.is_some() {
        match &existing {
            ExistingDshSelection::Resolved(selection) => {
                Some((selection.provider.clone(), selection.model.clone()))
            }
            ExistingDshSelection::Absent => {
                Some(("deepseek-official".to_owned(), "deepseek-flash".to_owned()))
            }
            ExistingDshSelection::Unresolved => return Err(Error::DshModelConfigUnresolved),
        }
    } else {
        None
    };
    if let Some((provider, model_id)) = requested {
        let effort = match reasoning_effort {
            Some(effort) => Some(dsh_effort_level(&provider, &model_id, effort)?.to_owned()),
            None => match &existing {
                ExistingDshSelection::Unresolved => return Err(Error::DshModelConfigUnresolved),
                ExistingDshSelection::Resolved(selection) if selection.provider == provider => {
                    preserved_dsh_reasoning_effort(selection)?
                }
                ExistingDshSelection::Absent | ExistingDshSelection::Resolved(_) => None,
            },
        };
        let rendered_provider = yaml_provider(&provider)?;
        let quoted_model = yaml_quote(&model_id)?;
        out.push_str("- id: agent-default-model\n");
        out.push_str("  config:\n");
        out.push_str(&format!("    provider: {rendered_provider}\n"));
        out.push_str(&format!("    model: {quoted_model}\n"));
        if let Some(effort) = effort {
            out.push_str(&format!("    reasoningEffort: {}\n", yaml_effort(&effort)?));
        }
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
    dsh_args_with_mode(patches, roots, thread, "workspace-write")
}

/// Arguments for a `dsh --profile headless` Reviewer Run under Polyclave's
/// outer host-verified Seatbelt.
///
/// Uses `danger-full-access` so `dsh-bash-sandbox` runs shell commands directly
/// under the outer Seatbelt instead of spawning a nested `sandbox-exec` (which
/// macOS Seatbelt rejects). Only used on the externally isolated reviewer path
/// (`dsh_command_from` fails closed without `WorkerIsolation`), where the outer
/// Seatbelt keeps the worktree and `.git` read-only and the reviewer overlay
/// disables `tool-fs` mutations.
pub fn dsh_reviewer_args_with_patches(patches: &[&Path], thread: Option<&str>) -> Vec<OsString> {
    dsh_args_with_mode(patches, &[], thread, "danger-full-access")
}

fn dsh_args_with_mode(
    patches: &[&Path],
    roots: &[PathBuf],
    thread: Option<&str>,
    permission_mode: &str,
) -> Vec<OsString> {
    let mut args = vec!["--profile".into(), "headless".into()];
    for patch in patches {
        push_option(&mut args, "--patch", patch);
    }
    args.extend(
        [
            "--json",
            "--permission-mode",
            permission_mode,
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
    dsh_command_from(ctx, isolation, user_dsh_home, false)
}

/// Builds a confined read-only `dsh` Reviewer command.
pub fn dsh_reviewer(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    dsh_reviewer_from(ctx, isolation, dsh_user_home().as_deref())
}

/// Variant of [`dsh_reviewer`] with an explicit user `DSH_HOME` for deterministic tests.
pub fn dsh_reviewer_from(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
    user_dsh_home: Option<&Path>,
) -> Result<WorkerCommand, Error> {
    dsh_command_from(ctx, isolation, user_dsh_home, true)
}

fn dsh_command_from(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
    user_dsh_home: Option<&Path>,
    review_only: bool,
) -> Result<WorkerCommand, Error> {
    let isolation = isolation.ok_or(Error::IsolationUnavailable(Vendor::Dsh))?;
    let paths = roots(ctx)?;
    let user_patch = dsh_user_headless_patch_from(user_dsh_home);
    let mut yaml = render_dsh_patch_yaml_for_profile(
        Some((ctx.mcp_url, ctx.token)),
        dsh_model_override(ctx.model),
        ctx.reasoning_effort,
        user_patch.as_deref(),
    )?;
    if review_only {
        // Under Polyclave's outer host-verified Seatbelt, dsh uses
        // `danger-full-access` so its shell runs without nested `sandbox-exec`.
        // Cordis `--patch` replaces `target.config` wholesale
        // (`@deepseek-ai/cordis-plugin-include/src/patch.ts`), so restate all
        // `tool-fs` tool switches (`@deepseek-ai/dsh-tool-fs/src/index.ts`):
        // keep `read` and `readImage` enabled while disabling the three
        // file-mutation tools (`write`, `edit`, `applyPatch`); schemastery
        // supplies the numeric read-cap defaults. Outer Seatbelt remains the
        // real write barrier for the worktree and `.git`.
        yaml.push_str(
            "- id: tool-fs\n  config:\n    read: true\n    readImage: true\n    write: false\n    edit: false\n    applyPatch: false\n",
        );
    }
    let staging_tmp = prepare_staging_tmp_dir(&paths[1])?;
    let executable = resolve_cli_binary(ctx.executable)?;
    let scratch = prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let patch = tmp_dsh_patch_path(ctx.state_dir, ctx.turn_id);
    // The user's own headless profile layer (model and provider definitions,
    // key names only) goes before Polyclave's overlay, so the overlay wins.
    let mut patches: Vec<&Path> = Vec::new();
    if let Some(ref user_patch) = user_patch {
        patches.push(user_patch.as_path());
    }
    patches.push(&patch);
    let args = if review_only {
        dsh_reviewer_args_with_patches(&patches, ctx.thread)
    } else {
        let dsh_roots = [paths[0].clone(), staging_tmp];
        dsh_args_with_patches(&patches, &dsh_roots, ctx.thread)
    };
    let isolation_roots = [paths[0].clone(), paths[1].clone(), scratch.clone()];
    let (executable, args) = if review_only {
        isolation.verified_reviewer_command_for(
            Vendor::Dsh,
            &executable,
            &args,
            &isolation_roots,
            Some(&patch),
            ctx.mcp_url,
        )?
    } else {
        isolation.verified_worker_command_for(
            Vendor::Dsh,
            &executable,
            &args,
            &isolation_roots,
            Some(&patch),
            ctx.mcp_url,
        )?
    };
    let isolated_home = prepare_isolated_home_from(ctx.state_dir, Vendor::Dsh, user_dsh_home)?;
    // Only write the token-bearing overlay once the run can actually start.
    write_private_file(&patch, yaml.as_bytes())?;
    let mut env = base_environment();
    apply_temp_dir_env(&scratch, &mut env, &[])?;
    if review_only {
        apply_reviewer_build_env(&scratch, &mut env)?;
    }
    env.push(("DSH_HOME".into(), isolated_home.into_os_string()));
    // `dsh` authenticates MCP through the overlay's Authorization header, so the
    // token never reaches the environment of the tools it runs.
    let permission_mode = if review_only {
        "danger-full-access"
    } else {
        "workspace-write"
    };
    env.push(("DSH_PERMISSION_MODE".into(), permission_mode.into()));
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
