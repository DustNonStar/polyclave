use crate::{
    apply_reviewer_build_env, apply_temp_dir_env, base_environment, prepare_isolated_home,
    prepare_staging_tmp_dir, prepare_worker_scratch_dir, roots, Error, WorkerCommand,
    WorkerContext, WorkerIsolation,
};
use polyclave_os::resolve_cli_binary;
use polyclave_proto::{AgentEvent, Vendor};
use serde_json::Value;
use std::path::Path;

/// The Antigravity Worker as an ACP session behind the host bridge.
///
/// `bridge` is the `polyclaved` executable; it runs `agy acp` with the isolated
/// Antigravity home as `--gemini-dir`, so only the host MCP server is loaded.
/// The bridge launch itself is wrapped by `isolation` (Seatbelt on macOS), so
/// both the bridge and its `agy acp` child inherit the profile.
/// The prompt goes to the bridge on stdin and the token in
/// `POLYCLAVE_MCP_TOKEN`. No MCP configuration is written to disk.
pub fn agy_acp_worker(
    ctx: &WorkerContext<'_>,
    bridge: &Path,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    agy_acp_command(ctx, bridge, isolation, crate::acp::PermissionPolicy::Worker)
}

/// The Antigravity Reviewer as a read-only ACP session behind the host bridge.
///
/// Mirrors [`crate::mcode_acp_reviewer`]: uses `PermissionPolicy::Reviewer`,
/// omits `--add-dir` and `resume`, and wraps the bridge with
/// [`WorkerIsolation::verified_reviewer_command_for`] so the worktree and
/// `.git` stay read-only even if the vendor ignores ACP permissions.
pub fn agy_acp_reviewer(
    ctx: &WorkerContext<'_>,
    bridge: &Path,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    agy_acp_command(
        ctx,
        bridge,
        isolation,
        crate::acp::PermissionPolicy::Reviewer,
    )
}

fn agy_acp_command(
    ctx: &WorkerContext<'_>,
    bridge: &Path,
    isolation: Option<&dyn WorkerIsolation>,
    permission_policy: crate::acp::PermissionPolicy,
) -> Result<WorkerCommand, Error> {
    let isolation = isolation.ok_or(Error::IsolationUnavailable(Vendor::Agy))?;
    let paths = roots(ctx)?;
    let is_worker = permission_policy == crate::acp::PermissionPolicy::Worker;
    let staging_tmp = prepare_staging_tmp_dir(&paths[1])?;
    let agy = resolve_cli_binary(ctx.executable)?;
    let isolated_home = prepare_isolated_home(ctx.state_dir, Vendor::Agy)?;
    // The print-mode Worker left a token-bearing MCP file here; never keep one.
    let _ = std::fs::remove_file(isolated_home.join("mcp_config.json"));
    let build = is_worker
        .then(|| crate::prepared_build_target(ctx.state_dir, &paths[0]))
        .flatten();
    let opts = crate::acp::BridgeOptions {
        agy,
        gemini_dir: isolated_home,
        cwd: paths[0].clone(),
        add_dirs: if is_worker {
            std::iter::once(staging_tmp).chain(build.clone()).collect()
        } else {
            Vec::new()
        },
        model: ctx.model.map(str::to_owned),
        resume: if is_worker {
            ctx.thread.map(str::to_owned)
        } else {
            None
        },
        mcp_url: Some(ctx.mcp_url.to_owned()),
        permission_policy,
        strict_resume: false,
    };
    let bridge_args = crate::acp::bridge_args(&opts);
    let scratch = prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let mut isolation_roots = vec![paths[0].clone(), paths[1].clone(), scratch.clone()];
    isolation_roots.extend(build.clone());
    let (executable, args) = if is_worker {
        isolation.verified_worker_command_for(
            Vendor::Agy,
            bridge,
            &bridge_args,
            &isolation_roots,
            None,
            ctx.mcp_url,
        )?
    } else {
        isolation.verified_reviewer_command_for(
            Vendor::Agy,
            bridge,
            &bridge_args,
            &isolation_roots,
            None,
            ctx.mcp_url,
        )?
    };
    let mut env = base_environment();
    apply_temp_dir_env(&scratch, &mut env, &[])?;
    if !is_worker {
        apply_reviewer_build_env(&scratch, &mut env)?;
    }
    crate::apply_worker_build_env(build.as_deref(), &mut env);
    // `--gemini-dir` is what keeps the user's global MCP servers out (verified
    // live: only `host` is listed). The home variables point at the same
    // isolated directory as a second guard.
    env.push((
        "GEMINI_HOME".into(),
        opts.gemini_dir.clone().into_os_string(),
    ));
    env.push(("AGY_HOME".into(), opts.gemini_dir.clone().into_os_string()));
    env.push(("POLYCLAVE_MCP_TOKEN".into(), ctx.token.into()));
    Ok(WorkerCommand {
        executable,
        args,
        env,
        cwd: paths[0].clone(),
    })
}

pub fn parse_agy(line: &str) -> Option<AgentEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    if let Some(event) = v["event"].as_str() {
        return match event {
            "init" => v["conversation_id"]
                .as_str()
                .or_else(|| v["session_id"].as_str())
                .filter(|id| !id.is_empty())
                .map(|id| AgentEvent::Session { id: id.into() }),
            "result" => {
                let res = &v["result"];
                let is_error = res["status"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("ERROR"))
                    || res["error"].as_str().is_some_and(|e| !e.is_empty());
                Some(AgentEvent::Finished { success: !is_error })
            }
            "thought" | "thinking" => {
                let text = v["text"]
                    .as_str()
                    .or_else(|| v["content"].as_str())?
                    .to_owned();
                (!text.is_empty()).then_some(AgentEvent::ReasoningDelta { text })
            }
            // agy 1.5 print mode: an agent step carries its text as `text_delta`,
            // and the step's DONE update may carry only final `text`.
            "step_update" => {
                let step = &v["step_update"];
                if step["step_type"] != "agent_response" {
                    return None;
                }
                let delta = step["text_delta"].as_str().filter(|t| !t.is_empty());
                let done_text = step["state"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("DONE"))
                    .then(|| step["text"].as_str().filter(|t| !t.is_empty()))
                    .flatten();
                let text = delta.or(done_text)?.to_owned();
                Some(AgentEvent::TextDelta { text })
            }
            "text" | "content" | "delta" => {
                let text = v["text"]
                    .as_str()
                    .or_else(|| v["content"].as_str())?
                    .to_owned();
                (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
            }
            _ => None,
        };
    }
    match v["type"].as_str()? {
        "init" => Some(AgentEvent::Session {
            id: v["session_id"].as_str()?.into(),
        }),
        "system" if v["subtype"] == "init" => Some(AgentEvent::Session {
            id: v["session_id"].as_str()?.into(),
        }),
        "message" => {
            let role = v["role"].as_str();
            let text = v["content"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            if text.is_empty() {
                return None;
            }
            match role {
                Some("assistant") | Some("model") | None => Some(AgentEvent::TextDelta { text }),
                Some("thought") | Some("thinking") => Some(AgentEvent::ReasoningDelta { text }),
                _ => None,
            }
        }
        "thought" | "thinking" => {
            let text = v["content"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::ReasoningDelta { text })
        }
        "content" | "text" => {
            let text = v["text"]
                .as_str()
                .or_else(|| v["content"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "stream_event" if v["event"]["type"] == "content_block_delta" => {
            let d = &v["event"]["delta"];
            match d["type"].as_str()? {
                "text_delta" => Some(AgentEvent::TextDelta {
                    text: d["text"].as_str()?.into(),
                }),
                "thinking_delta" => Some(AgentEvent::ReasoningDelta {
                    text: d["thinking"].as_str()?.into(),
                }),
                _ => None,
            }
        }
        "result" => {
            let is_error = v["is_error"]
                .as_bool()
                .or_else(|| v["status"].as_str().map(|s| s != "success"))
                .unwrap_or_else(|| {
                    v["subtype"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("error"))
                });
            Some(AgentEvent::Finished { success: !is_error })
        }
        _ => None,
    }
}
