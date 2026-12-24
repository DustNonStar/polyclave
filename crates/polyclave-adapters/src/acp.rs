//! Antigravity (`agy`) adapter over the Agent Client Protocol.
//!
//! `agy -p` loads the user's global MCP servers and never the host's, so print
//! mode cannot reach host tools or isolate a read-only reviewer. Workers, Hub
//! sessions, and PR Gate reviewers therefore run `agy acp` behind this bridge:
//!
//! - `--gemini-dir` (plus `GEMINI_HOME` / `AGY_HOME`) points at the isolated
//!   Antigravity home, so the user's global MCP configuration is not loaded;
//! - `session/new` (or `session/load` to continue a thread) passes either the
//!   host MCP server with the turn's bearer token or `mcpServers: []` when no
//!   MCP server is configured;
//! - permission requests follow `--permission-policy`: `worker` allows each tool
//!   call once, `host_tools_only` allows once only for host MCP tool calls and
//!   rejects everything else once (or cancels when no usable `reject_once` option
//!   is offered), and `deny_all` cancels every request;
//! - the session's updates are printed as the line format `parse_agy` reads.
//!
//! The bridge runs as `polyclaved __agy-acp-bridge ...` (or in-process via
//! [`run_bridge`] for one-shot reviews). The prompt arrives on stdin and any
//! host token in `POLYCLAVE_MCP_TOKEN`; neither is ever put on a command line.
use crate::{apply_temp_dir_env, base_environment, private_dir, Error as AdapterError};
use polyclave_os::{canonical_real_path, ManagedChild};
use polyclave_proto::Vendor;
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// The first argument that selects the bridge inside `polyclaved`.
pub const AGY_ACP_BRIDGE_ARG: &str = "__agy-acp-bridge";
const REDACTED: &str = "[REDACTED]";
const SESSION_NOT_FOUND_CODE: &str = "session_not_found";
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Which ACP CLI binary the host bridge drives.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AcpAgent {
    #[default]
    Agy,
    Mcode,
}

impl AcpAgent {
    /// CLI flag value representing this agent.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Mcode => "mcode",
        }
    }

    /// Parses a CLI flag value into an [`AcpAgent`].
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "agy" => Some(Self::Agy),
            "mcode" => Some(Self::Mcode),
            _ => None,
        }
    }

    /// The vendor this agent belongs to.
    pub fn vendor(self) -> Vendor {
        match self {
            Self::Agy => Vendor::Agy,
            Self::Mcode => Vendor::Mcode,
        }
    }
}

/// Permission policy for `session/request_permission` requests from an ACP child.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PermissionPolicy {
    /// Allow each tool call once (`allow_once`), or cancel if unavailable.
    #[default]
    Worker,
    /// Allow once only when the request's tool call belongs to the `host` MCP
    /// server; reject everything else once (`reject_once`), or cancel if no
    /// usable `reject_once` option is offered.
    HostToolsOnly,
    /// Allow read-only tools, shell execution, network fetch, `host` MCP tools,
    /// and non-plugin user MCP tools whose server is in
    /// [`crate::ALLOWED_USER_MCP_SERVERS`] with `allow_once`; refuse
    /// `edit`, `delete`, `move`, all other non-host MCP / plugin tools (such as
    /// `mcode-browser`), and missing or unknown kinds. Outer Seatbelt blocks
    /// writes to the worktree and `.git`.
    Reviewer,
    /// Cancel every permission request.
    DenyAll,
}

impl PermissionPolicy {
    /// CLI flag value representing this policy.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::HostToolsOnly => "host_tools_only",
            Self::Reviewer => "reviewer",
            Self::DenyAll => "deny_all",
        }
    }

    /// Parses a CLI flag value into a [`PermissionPolicy`].
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "worker" => Some(Self::Worker),
            "host_tools_only" => Some(Self::HostToolsOnly),
            "reviewer" => Some(Self::Reviewer),
            "deny_all" => Some(Self::DenyAll),
            _ => None,
        }
    }
}

/// Options the Worker, Hub, or Reviewer command passes to the `agy` bridge.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BridgeOptions {
    pub agy: PathBuf,
    pub gemini_dir: PathBuf,
    pub cwd: PathBuf,
    pub add_dirs: Vec<PathBuf>,
    pub model: Option<String>,
    pub resume: Option<String>,
    pub mcp_url: Option<String>,
    pub permission_policy: PermissionPolicy,
    pub strict_resume: bool,
}

/// Agent-agnostic options passed to the host ACP bridge (`agy` or `mcode`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AcpBridgeOptions {
    pub agent: AcpAgent,
    pub executable: PathBuf,
    pub data_dir: PathBuf,
    pub cwd: PathBuf,
    pub add_dirs: Vec<PathBuf>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub resume: Option<String>,
    pub mcp_url: Option<String>,
    pub permission_policy: PermissionPolicy,
    pub strict_resume: bool,
}

impl From<&BridgeOptions> for AcpBridgeOptions {
    fn from(opts: &BridgeOptions) -> Self {
        Self {
            agent: AcpAgent::Agy,
            executable: opts.agy.clone(),
            data_dir: opts.gemini_dir.clone(),
            cwd: opts.cwd.clone(),
            add_dirs: opts.add_dirs.clone(),
            model: opts.model.clone(),
            reasoning_effort: None,
            resume: opts.resume.clone(),
            mcp_url: opts.mcp_url.clone(),
            permission_policy: opts.permission_policy,
            strict_resume: opts.strict_resume,
        }
    }
}

/// Parses the agent-agnostic bridge arguments that follow [`AGY_ACP_BRIDGE_ARG`].
pub fn parse_acp_bridge_args(args: &[OsString]) -> Option<AcpBridgeOptions> {
    let mut opts = AcpBridgeOptions::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let flag_str = flag.to_str()?;
        if flag_str == "--strict-resume" {
            opts.strict_resume = true;
            continue;
        }
        let value = it.next()?;
        match flag_str {
            "--agent" => opts.agent = AcpAgent::parse(value.to_str()?)?,
            "--agy" | "--executable" => opts.executable = PathBuf::from(value),
            "--gemini-dir" | "--data-dir" => opts.data_dir = PathBuf::from(value),
            "--cwd" => opts.cwd = PathBuf::from(value),
            "--add-dir" => opts.add_dirs.push(PathBuf::from(value)),
            "--model" => opts.model = Some(value.to_str()?.to_owned()),
            "--reasoning-effort" => opts.reasoning_effort = Some(value.to_str()?.to_owned()),
            "--resume" => opts.resume = Some(value.to_str()?.to_owned()),
            "--mcp-url" => {
                let url = value.to_str()?;
                if url.is_empty() {
                    return None;
                }
                opts.mcp_url = Some(url.to_owned());
            }
            "--permission-policy" => {
                opts.permission_policy = PermissionPolicy::parse(value.to_str()?)?;
            }
            _ => return None,
        }
    }
    let complete = !opts.executable.as_os_str().is_empty()
        && !opts.data_dir.as_os_str().is_empty()
        && !opts.cwd.as_os_str().is_empty();
    complete.then_some(opts)
}

/// Builds the bridge arguments, the inverse of [`parse_acp_bridge_args`].
pub fn acp_bridge_args(opts: &AcpBridgeOptions) -> Vec<OsString> {
    if opts.agent == AcpAgent::Agy && opts.reasoning_effort.is_none() {
        let legacy = BridgeOptions {
            agy: opts.executable.clone(),
            gemini_dir: opts.data_dir.clone(),
            cwd: opts.cwd.clone(),
            add_dirs: opts.add_dirs.clone(),
            model: opts.model.clone(),
            resume: opts.resume.clone(),
            mcp_url: opts.mcp_url.clone(),
            permission_policy: opts.permission_policy,
            strict_resume: opts.strict_resume,
        };
        return bridge_args(&legacy);
    }
    let mut args: Vec<OsString> = vec![AGY_ACP_BRIDGE_ARG.into()];
    let mut push = |flag: &str, value: OsString| {
        args.push(flag.into());
        args.push(value);
    };
    push("--agent", opts.agent.as_str().into());
    push("--executable", opts.executable.clone().into_os_string());
    push("--data-dir", opts.data_dir.clone().into_os_string());
    push("--cwd", opts.cwd.clone().into_os_string());
    for dir in &opts.add_dirs {
        push("--add-dir", dir.clone().into_os_string());
    }
    if let Some(model) = &opts.model {
        push("--model", model.into());
    }
    if let Some(effort) = &opts.reasoning_effort {
        push("--reasoning-effort", effort.into());
    }
    if let Some(resume) = &opts.resume {
        push("--resume", resume.into());
    }
    if let Some(mcp_url) = &opts.mcp_url {
        push("--mcp-url", mcp_url.into());
    }
    push(
        "--permission-policy",
        opts.permission_policy.as_str().into(),
    );
    if opts.strict_resume {
        args.push("--strict-resume".into());
    }
    args
}

/// The confined launch of a one-shot ACP agent, as verified by the host's
/// isolation.
///
/// The bridge stays in the Hub and starts the agent through `program` with
/// `args` in front of the agent's own arguments, so the agent and everything it
/// starts inherit the confinement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneShotLaunch {
    /// Program the bridge starts instead of the agent binary.
    pub program: PathBuf,
    /// Arguments in front of the agent's own arguments. They end with the agent
    /// executable, as the host's isolation returns it.
    pub args: Vec<OsString>,
    /// Per-call scratch directory used as the agent's `TMPDIR`/`TMP`/`TEMP`.
    pub scratch: PathBuf,
}

/// Host confinement for a one-shot ACP reviewer or council seat (`agy`,
/// `mcode`).
///
/// Implemented by the host's `WorkerIsolation` Seatbelt isolation, which builds
/// the same reviewer profile a `review_only` Run gets. A host without an
/// implementation has none, and a one-shot must then be refused: it never runs
/// unconfined.
pub trait OneShotIsolation: Send + Sync {
    /// Returns the program to start and the arguments in front of `agent`'s own
    /// arguments, ending with `agent` itself.
    ///
    /// `workdir` is the directory the agent reviews: readable, never writable.
    /// `home` is the agent's Hub home and `writable` the further writable roots
    /// (the per-call scratch directory, the mcode launcher's marker directory).
    fn verified_one_shot_command(
        &self,
        vendor: Vendor,
        agent: &Path,
        workdir: &Path,
        home: &Path,
        writable: &[PathBuf],
    ) -> Result<(PathBuf, Vec<OsString>), AdapterError>;
}

/// The host's one-shot isolation: the `WorkerIsolation` Seatbelt isolation on
/// macOS, `None` where the platform has no isolation implementation.
pub fn one_shot_isolation(state_dir: &Path) -> Option<Arc<dyn OneShotIsolation>> {
    #[cfg(target_os = "macos")]
    {
        crate::MacosSeatbeltIsolation::detect(state_dir)
            .map(|isolation| Arc::new(isolation) as Arc<dyn OneShotIsolation>)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state_dir;
        None
    }
}

/// Creates the per-call scratch directory of a one-shot under `<state>/tmp`
/// (`0700`) and returns its canonical path. The caller removes it when the
/// one-shot ends.
pub fn one_shot_scratch_dir(state_dir: &Path) -> Result<PathBuf, AdapterError> {
    private_dir(&state_dir.join("tmp"))?;
    let scratch = state_dir
        .join("tmp")
        .join(format!("oneshot-{}", uuid::Uuid::new_v4()));
    private_dir(&scratch)?;
    Ok(canonical_real_path(&scratch)?)
}

/// Parses the bridge arguments that follow [`AGY_ACP_BRIDGE_ARG`].
pub fn parse_bridge_args(args: &[OsString]) -> Option<BridgeOptions> {
    let mut opts = BridgeOptions::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let flag_str = flag.to_str()?;
        if flag_str == "--strict-resume" {
            opts.strict_resume = true;
            continue;
        }
        let value = it.next()?;
        match flag_str {
            "--agy" => opts.agy = PathBuf::from(value),
            "--gemini-dir" => opts.gemini_dir = PathBuf::from(value),
            "--cwd" => opts.cwd = PathBuf::from(value),
            "--add-dir" => opts.add_dirs.push(PathBuf::from(value)),
            "--model" => opts.model = Some(value.to_str()?.to_owned()),
            "--resume" => opts.resume = Some(value.to_str()?.to_owned()),
            "--mcp-url" => {
                let url = value.to_str()?;
                if url.is_empty() {
                    return None;
                }
                opts.mcp_url = Some(url.to_owned());
            }
            "--permission-policy" => {
                opts.permission_policy = PermissionPolicy::parse(value.to_str()?)?;
            }
            _ => return None,
        }
    }
    let complete = !opts.agy.as_os_str().is_empty()
        && !opts.gemini_dir.as_os_str().is_empty()
        && !opts.cwd.as_os_str().is_empty();
    complete.then_some(opts)
}

/// Builds the bridge arguments, the inverse of [`parse_bridge_args`].
pub fn bridge_args(opts: &BridgeOptions) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![AGY_ACP_BRIDGE_ARG.into()];
    let mut push = |flag: &str, value: OsString| {
        args.push(flag.into());
        args.push(value);
    };
    push("--agy", opts.agy.clone().into_os_string());
    push("--gemini-dir", opts.gemini_dir.clone().into_os_string());
    push("--cwd", opts.cwd.clone().into_os_string());
    for dir in &opts.add_dirs {
        push("--add-dir", dir.clone().into_os_string());
    }
    if let Some(model) = &opts.model {
        push("--model", model.into());
    }
    if let Some(resume) = &opts.resume {
        push("--resume", resume.into());
    }
    if let Some(mcp_url) = &opts.mcp_url {
        push("--mcp-url", mcp_url.into());
    }
    push(
        "--permission-policy",
        opts.permission_policy.as_str().into(),
    );
    if opts.strict_resume {
        args.push("--strict-resume".into());
    }
    args
}

/// The `session/new` / `session/load` MCP list: the host server only.
pub fn host_mcp_servers(url: &str, token: &str) -> Value {
    json!([{
        "type": "http",
        "name": "host",
        "url": url,
        "headers": [{"name": "Authorization", "value": format!("Bearer {token}")}],
    }])
}

/// Translates one ACP `session/update` into the line `parse_agy` reads, if any.
pub fn translate_update(update: &Value) -> Option<Value> {
    let text = update["content"]["text"].as_str().filter(|t| !t.is_empty());
    match update["sessionUpdate"].as_str()? {
        "agent_message_chunk" => Some(json!({"event": "text", "text": text?})),
        "agent_thought_chunk" => Some(json!({"event": "thought", "text": text?})),
        _ => None,
    }
}

fn optional_object(v: Option<&Value>) -> Option<Option<&serde_json::Map<String, Value>>> {
    match v {
        None | Some(Value::Null) => Some(None),
        Some(Value::Object(map)) => Some(Some(map)),
        Some(_) => None,
    }
}

fn is_valid_tool_ident(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn strip_host_mcp_tool_prefix(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__host__")
        .or_else(|| name.strip_prefix("mcp_host_"))
        .filter(|t| is_valid_tool_ident(t))
}

fn has_mcp_prefix(name: &str) -> bool {
    name.get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case("mcp_"))
}

fn split_title_token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    let end = s.find([' ', '\t', ':']).unwrap_or(s.len());
    (end > 0).then(|| (&s[..end], &s[end..]))
}

/// The tool name in the `MCP Tool <name>` title form `agy` 1.5.26 uses for host
/// MCP tool calls. `Some("")` when the title has that form but names nothing;
/// the caller rejects an empty or malformed name like any other candidate.
fn title_mcp_tool_name(title: &str) -> Option<&str> {
    let (first, rest) = split_title_token(title)?;
    if !first.eq_ignore_ascii_case("mcp") {
        return None;
    }
    let (second, rest) = split_title_token(rest)?;
    if !second.eq_ignore_ascii_case("tool") {
        return None;
    }
    Some(rest.trim().trim_start_matches(':').trim())
}

/// `agy` 1.5.26 (captured on the host) asks permission for every MCP tool call
/// as `kind: "execute"`, `name: "call_mcp_tool"`, with no `_meta`; the server
/// and tool are in `rawInput` (and `args`) as `ServerName` / `ToolName`. Allowed
/// only when `rawInput` names exactly the `host` server and one plain tool name,
/// `args` (when present) says the same, and the title (when present) is
/// `MCP Tool <that name>`. Anything else fails closed.
fn is_agy_call_mcp_tool_for_host(tool_call: &serde_json::Map<String, Value>) -> bool {
    if tool_call.get("kind").and_then(Value::as_str) != Some("execute") {
        return false;
    }
    let ids = |v: Option<&Value>| -> Option<(String, String)> {
        let o = v?.as_object()?;
        let server = o.get("ServerName")?.as_str()?.to_owned();
        let tool = o.get("ToolName")?.as_str()?.to_owned();
        Some((server, tool))
    };
    let Some((server, tool)) = ids(tool_call.get("rawInput")) else {
        return false;
    };
    if server != "host"
        || tool.is_empty()
        || !tool
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return false;
    }
    if let Some(args) = tool_call.get("args").filter(|v| !v.is_null()) {
        if ids(Some(args)).as_ref() != Some(&(server.clone(), tool.clone())) {
            return false;
        }
    }
    match tool_call.get("title") {
        None | Some(Value::Null) => true,
        Some(t) => t.as_str() == Some(format!("MCP Tool {tool}").as_str()),
    }
}

/// Checks whether a `session/request_permission` payload unambiguously identifies
/// a tool belonging to the `host` MCP server. Fails closed on missing,
/// conflicting, or ambiguous payloads.
///
/// The tool call is identified by the request's MCP server identity, whatever
/// `toolCall.kind` is: `other` is the historical ACP shape, and `agy` 1.5.26
/// reports host MCP tool calls as `execute`. Every server-name candidate that is
/// present must say `host`, the tool-name candidates must agree on one host
/// tool (for `execute`, the `MCP Tool <name>` title form counts as one), and the
/// earlier title-token check still applies. For `kind: "execute"` the payload
/// must also name the `host` server explicitly (a bare `mcp_host_` tool name is
/// not enough) and must name that tool, so a built-in shell or edit tool with no
/// MCP identity stays refused.
pub fn is_host_mcp_tool_call(params: &Value) -> bool {
    let Some(tool_call) = params.get("toolCall").and_then(Value::as_object) else {
        return false;
    };
    if tool_call.get("name").and_then(Value::as_str) == Some("call_mcp_tool") {
        return is_agy_call_mcp_tool_for_host(tool_call);
    }
    let Some(kind) = tool_call.get("kind").and_then(Value::as_str) else {
        return false;
    };
    if !matches!(kind, "other" | "execute") {
        return false;
    }
    let is_execute = kind == "execute";
    let Some(tc_meta) = optional_object(tool_call.get("_meta")) else {
        return false;
    };
    let Some(params_meta) = optional_object(params.get("_meta")) else {
        return false;
    };
    let Some(tc_mcp) = optional_object(tc_meta.and_then(|m| m.get("mcp"))) else {
        return false;
    };
    let Some(params_mcp) = optional_object(params_meta.and_then(|m| m.get("mcp"))) else {
        return false;
    };
    let Some(tc_claude_code) = optional_object(tc_meta.and_then(|m| m.get("claudeCode"))) else {
        return false;
    };
    let Some(params_claude_code) = optional_object(params_meta.and_then(|m| m.get("claudeCode")))
    else {
        return false;
    };

    let server_candidates = [
        tc_meta.and_then(|m| m.get("mcpServer")),
        tc_meta.and_then(|m| m.get("serverName")),
        tc_meta.and_then(|m| m.get("server")),
        tc_mcp.and_then(|m| m.get("server")),
        tc_mcp.and_then(|m| m.get("serverName")),
        tool_call.get("mcpServer"),
        tool_call.get("serverName"),
        tool_call.get("server"),
        params_meta.and_then(|m| m.get("mcpServer")),
        params_meta.and_then(|m| m.get("serverName")),
        params_meta.and_then(|m| m.get("server")),
        params_mcp.and_then(|m| m.get("server")),
        params_mcp.and_then(|m| m.get("serverName")),
        params.get("mcpServer"),
        params.get("serverName"),
        params.get("server"),
    ];
    let mut saw_host_server = false;
    for candidate in server_candidates.into_iter().flatten() {
        if candidate.is_null() {
            continue;
        }
        match candidate.as_str() {
            Some("host") => saw_host_server = true,
            _ => return false,
        }
    }

    // `agy` 1.5.26 titles a host MCP tool call `MCP Tool <name>`; for `execute`
    // that title is as authoritative as a `toolName` field and must agree with
    // it. It is read only for `execute`: under `other` a title-derived
    // `mcp_host_` prefix would become new evidence of the host server that this
    // payload shape never carried, which would loosen the existing rule.
    let title_mcp_name = tool_call
        .get("title")
        .and_then(Value::as_str)
        .filter(|_| is_execute)
        .and_then(title_mcp_tool_name)
        .map(Value::from);

    let tool_name_candidates = [
        tool_call.get("toolName"),
        tool_call.get("name"),
        title_mcp_name.as_ref(),
        tc_meta.and_then(|m| m.get("toolName")),
        tc_meta.and_then(|m| m.get("name")),
        tc_claude_code.and_then(|m| m.get("toolName")),
        tc_mcp.and_then(|m| m.get("toolName")),
        tc_mcp.and_then(|m| m.get("name")),
        tc_mcp.and_then(|m| m.get("tool")),
        params_meta.and_then(|m| m.get("toolName")),
        params_meta.and_then(|m| m.get("name")),
        params_claude_code.and_then(|m| m.get("toolName")),
        params_mcp.and_then(|m| m.get("toolName")),
        params_mcp.and_then(|m| m.get("name")),
        params_mcp.and_then(|m| m.get("tool")),
    ];
    let mut saw_host_prefixed_tool = false;
    let mut canonical_tool: Option<&str> = None;
    for candidate in tool_name_candidates.into_iter().flatten() {
        if candidate.is_null() {
            continue;
        }
        let Some(name) = candidate.as_str() else {
            return false;
        };
        let bare = if let Some(bare) = strip_host_mcp_tool_prefix(name) {
            saw_host_prefixed_tool = true;
            bare
        } else if has_mcp_prefix(name) {
            return false;
        } else if is_valid_tool_ident(name) {
            if !saw_host_server {
                return false;
            }
            name
        } else {
            return false;
        };
        if let Some(prev) = canonical_tool {
            if prev != bare {
                return false;
            }
        } else {
            canonical_tool = Some(bare);
        }
    }

    if !(saw_host_server || saw_host_prefixed_tool) {
        return false;
    }

    if is_execute && (!saw_host_server || canonical_tool.is_none()) {
        // `execute` is also the kind of `agy`'s built-in shell tool, so for it a
        // prefixed tool name alone is not evidence of the host MCP server.
        return false;
    }

    if let Some(title_val) = tool_call.get("title") {
        if !title_val.is_null() {
            let Some(title) = title_val.as_str() else {
                return false;
            };
            if let Some(tok) = title.trim().split([' ', '(', ':']).next() {
                if has_mcp_prefix(tok) && strip_host_mcp_tool_prefix(tok).is_none() {
                    return false;
                }
            }
        }
    }
    true
}

fn select_option_by_kind_or_cancel(params: &Value, kind: &str) -> Value {
    let options = params["options"].as_array().cloned().unwrap_or_default();
    let chosen = options.iter().find(|o| o["kind"] == kind);
    match chosen.and_then(|o| o["optionId"].as_str()) {
        Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
        None => json!({"outcome": {"outcome": "cancelled"}}),
    }
}

fn allow_once_or_cancel(params: &Value) -> Value {
    // Never "allow always": that would persist in the isolated home, which
    // every later Run shares.
    select_option_by_kind_or_cancel(params, "allow_once")
}

fn reject_once_or_cancel(params: &Value) -> Value {
    // Never "reject always": that would persist in the isolated home, which
    // every later Run shares.
    select_option_by_kind_or_cancel(params, "reject_once")
}

fn reject_once_or_cancel_for_host_tools_only(params: &Value) -> Value {
    let answer = reject_once_or_cancel(params);
    match answer["outcome"]["optionId"].as_str() {
        Some(id) if !id.trim().is_empty() => answer,
        _ => json!({"outcome": {"outcome": "cancelled"}}),
    }
}

/// Returns an unambiguous `reject_once` selection or cancels. Used before the
/// active `session/prompt` so setup/replay permission requests never approve,
/// never choose a persistent option, and cancel when options are missing,
/// malformed, duplicated, or share an `optionId` with another option.
fn reject_once_unambiguous_or_cancel(params: &Value) -> Value {
    let Some(options) = params.get("options").and_then(Value::as_array) else {
        return json!({"outcome": {"outcome": "cancelled"}});
    };
    let mut reject_id: Option<&str> = None;
    for option in options {
        let Some(obj) = option.as_object() else {
            return json!({"outcome": {"outcome": "cancelled"}});
        };
        if obj.get("kind").and_then(Value::as_str) == Some("reject_once") {
            let Some(id) = obj
                .get("optionId")
                .and_then(Value::as_str)
                .filter(|id| !id.trim().is_empty())
            else {
                return json!({"outcome": {"outcome": "cancelled"}});
            };
            if reject_id.is_some() {
                return json!({"outcome": {"outcome": "cancelled"}});
            }
            reject_id = Some(id);
        }
    }
    let Some(id) = reject_id else {
        return json!({"outcome": {"outcome": "cancelled"}});
    };
    let matching_id_count = options
        .iter()
        .filter(|o| o.get("optionId").and_then(Value::as_str) == Some(id))
        .count();
    if matching_id_count != 1 {
        return json!({"outcome": {"outcome": "cancelled"}});
    }
    json!({"outcome": {"outcome": "selected", "optionId": id}})
}

const INVALID_SESSION_DENIED_LABEL: &str = "permission request (invalid session identity)";

fn is_valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

fn refuse_permission_answer(params: &Value, policy: PermissionPolicy) -> Value {
    if policy == PermissionPolicy::DenyAll {
        json!({"outcome": {"outcome": "cancelled"}})
    } else {
        reject_once_unambiguous_or_cancel(params)
    }
}

fn validate_loaded_session_id(meta: &Value, expected: &str) -> Result<(), BridgeError> {
    if meta.is_null() {
        return Ok(());
    }
    let Some(obj) = meta.as_object() else {
        return Err(BridgeError::Other(
            "session/load returned an invalid session response".to_owned(),
        ));
    };
    match obj.get("sessionId") {
        None => Ok(()),
        Some(Value::String(got)) if is_valid_session_id(got) && got == expected => Ok(()),
        Some(_) => Err(BridgeError::Other(
            "session/load returned a conflicting or invalid session id".to_owned(),
        )),
    }
}

fn validated_created_session_id(created: &Value) -> Result<String, BridgeError> {
    let Some(obj) = created.as_object() else {
        return Err(BridgeError::Other(
            "session/new returned no session id".to_owned(),
        ));
    };
    let Some(raw) = obj.get("sessionId") else {
        return Err(BridgeError::Other(
            "session/new returned no session id".to_owned(),
        ));
    };
    let Some(id) = raw.as_str() else {
        return Err(BridgeError::Other(
            "session/new returned an invalid session id".to_owned(),
        ));
    };
    if !is_valid_session_id(id) {
        return Err(BridgeError::Other(
            "session/new returned an invalid session id".to_owned(),
        ));
    }
    Ok(id.to_owned())
}

fn permission_session_id_matches(raw_params: Option<&Value>, active_session_id: &str) -> bool {
    if !is_valid_session_id(active_session_id) {
        return false;
    }
    match raw_params {
        None | Some(Value::Null) => true,
        Some(Value::Object(obj)) => match obj.get("sessionId") {
            None => true,
            Some(Value::String(id)) => is_valid_session_id(id) && id == active_session_id,
            Some(_) => false,
        },
        Some(_) => false,
    }
}

fn permission_decision_for_request(
    method: &str,
    raw_params: Option<&Value>,
    active_session_id: Option<&str>,
    policy: PermissionPolicy,
    refuse_mcp_tools: bool,
    worktree: Option<&Path>,
    token: Option<&str>,
) -> (Value, Option<String>) {
    let params = raw_params.unwrap_or(&Value::Null);
    if method != "session/prompt" {
        return (refuse_permission_answer(params, policy), None);
    }
    let valid_session = active_session_id
        .is_some_and(|active_id| permission_session_id_matches(raw_params, active_id));
    if !valid_session {
        return (
            refuse_permission_answer(params, policy),
            Some(INVALID_SESSION_DENIED_LABEL.to_owned()),
        );
    }
    let answer = if refuse_mcp_tools
        && (is_host_mcp_tool_call(params) || is_non_host_mcp_tool_call(params))
    {
        refuse_permission_answer(params, policy)
    } else {
        permission_answer_for_worktree(params, policy, worktree)
    };
    let denied_label = is_denied_permission_answer(params, &answer)
        .then(|| format_denied_tool_call(params, token));
    (answer, denied_label)
}

fn is_denied_permission_answer(params: &Value, answer: &Value) -> bool {
    let outcome = &answer["outcome"];
    match outcome["outcome"].as_str() {
        Some("cancelled") => true,
        Some("selected") => {
            let Some(option_id) = outcome["optionId"].as_str() else {
                return false;
            };
            params["options"]
                .as_array()
                .and_then(|opts| {
                    opts.iter()
                        .find(|o| o["optionId"].as_str() == Some(option_id))
                })
                .and_then(|o| o["kind"].as_str())
                .is_some_and(|kind| kind.starts_with("reject"))
        }
        _ => false,
    }
}

const MAX_DENIED_TITLE_CHARS: usize = 64;
const MAX_DENIED_KIND_CHARS: usize = 24;
const MAX_DENIED_TOOLS: usize = 8;

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let keep = max_chars.saturating_sub(3);
        let mut out: String = prefix.chars().take(keep).collect();
        out.push_str("...");
        out
    } else {
        prefix
    }
}

fn sanitize_denied_part(raw: &str, token: Option<&str>, max_chars: usize) -> String {
    let secrets: Vec<String> = token
        .filter(|t| !t.is_empty())
        .map(|t| vec![t.to_owned()])
        .unwrap_or_default();
    let redacted = crate::output::redact_complete(raw, &secrets);
    let collapsed: String = redacted
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate_chars(&collapsed, max_chars)
}

fn format_denied_tool_call(params: &Value, token: Option<&str>) -> String {
    let tool_call = &params["toolCall"];
    let title = ["title", "name", "toolName"]
        .into_iter()
        .filter_map(|key| tool_call[key].as_str())
        .map(|raw| sanitize_denied_part(raw, token, MAX_DENIED_TITLE_CHARS))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "tool call".to_owned());
    let kind = tool_call["kind"]
        .as_str()
        .map(|raw| sanitize_denied_part(raw, token, MAX_DENIED_KIND_CHARS))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned());
    format!("{title} ({kind})")
}

fn resolve_path_for_containment(path: &Path) -> Option<PathBuf> {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            Component::RootDir => resolved.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    resolved.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_))
                ) {
                    resolved.pop();
                }
            }
            Component::Normal(part) => {
                resolved.push(part);
                if let Ok(canon) = canonical_real_path(&resolved) {
                    resolved = canon;
                } else if std::fs::symlink_metadata(&resolved)
                    .is_ok_and(|meta| meta.file_type().is_symlink())
                {
                    // Broken or cyclic symlink: fail closed rather than letting a
                    // subsequent `..` pop back into the worktree.
                    return None;
                }
            }
        }
    }
    Some(resolved)
}

fn is_raw_input_path_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "path"
            | "file_path"
            | "filepath"
            | "target_file"
            | "targetfile"
            | "destination"
            | "dest"
            | "source"
            | "src"
            | "old_path"
            | "oldpath"
            | "new_path"
            | "newpath"
            | "from"
            | "to"
            | "file"
            | "dir"
            | "directory"
    )
}

fn collect_edit_paths(params: &Value) -> Vec<&str> {
    let mut paths = Vec::new();
    let tool_call = &params["toolCall"];
    if let Some(locations) = tool_call["locations"].as_array() {
        for loc in locations {
            if let Some(path) = loc["path"].as_str().filter(|p| !p.trim().is_empty()) {
                paths.push(path);
            }
        }
    }
    if let Some(raw_input) = tool_call["rawInput"].as_object() {
        for (key, value) in raw_input {
            if is_raw_input_path_key(key) {
                if let Some(path) = value.as_str().filter(|p| !p.trim().is_empty()) {
                    paths.push(path);
                }
            } else if matches!(key.to_ascii_lowercase().as_str(), "paths" | "files") {
                if let Some(arr) = value.as_array() {
                    for item in arr {
                        if let Some(path) = item.as_str().filter(|p| !p.trim().is_empty()) {
                            paths.push(path);
                        }
                    }
                }
            }
        }
    }
    paths
}

fn is_outside_worktree_edit(params: &Value, worktree: &Path) -> bool {
    let Some(kind) = params["toolCall"]["kind"].as_str() else {
        return false;
    };
    if !matches!(
        kind.to_ascii_lowercase().as_str(),
        "edit" | "delete" | "move"
    ) {
        return false;
    }
    let Some(resolved_worktree) = resolve_path_for_containment(worktree) else {
        return true;
    };
    collect_edit_paths(params).into_iter().any(|raw| {
        let candidate = Path::new(raw);
        let joined = if candidate.is_relative() {
            worktree.join(candidate)
        } else {
            candidate.to_path_buf()
        };
        !resolve_path_for_containment(&joined)
            .is_some_and(|resolved| resolved.starts_with(&resolved_worktree))
    })
}

fn has_any_mcp_tool_prefix(name: &str) -> bool {
    has_mcp_prefix(name)
        || name
            .get(..4)
            .is_some_and(|p| p.eq_ignore_ascii_case("mcp:") || p.eq_ignore_ascii_case("mcp/"))
}

fn extract_mcp_server_from_tool_name(name: &str) -> Option<&str> {
    if let Some(rest) = name
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("mcp__"))
        .map(|_| &name[5..])
    {
        let (server, tool) = rest.split_once("__")?;
        return (!server.is_empty() && !tool.is_empty()).then_some(server);
    }
    if let Some(rest) = name
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("mcp:"))
        .map(|_| &name[4..])
    {
        let (server, tool) = rest.split_once(':')?;
        return (!server.is_empty() && !tool.is_empty()).then_some(server);
    }
    if let Some(rest) = name
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("mcp/"))
        .map(|_| &name[4..])
    {
        let (server, tool) = rest.split_once('/')?;
        return (!server.is_empty() && !tool.is_empty()).then_some(server);
    }
    if let Some(rest) = name
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("mcp_"))
        .map(|_| &name[4..])
    {
        for &allowed in crate::ALLOWED_USER_MCP_SERVERS {
            if let Some(tool) = rest
                .strip_prefix(allowed)
                .and_then(|after| after.strip_prefix('_'))
            {
                if !tool.is_empty() {
                    return Some(allowed);
                }
            }
        }
    }
    None
}

fn has_plugin_marker(params: &Value, tool_call: &serde_json::Map<String, Value>) -> bool {
    let tc_meta = tool_call.get("_meta").and_then(Value::as_object);
    let params_meta = params.get("_meta").and_then(Value::as_object);
    [
        tool_call.get("plugin"),
        tool_call.get("pluginName"),
        tool_call.get("mcpPlugin"),
        tc_meta.and_then(|m| m.get("plugin")),
        tc_meta.and_then(|m| m.get("pluginName")),
        tc_meta.and_then(|m| m.get("mcpPlugin")),
        params_meta.and_then(|m| m.get("plugin")),
        params_meta.and_then(|m| m.get("pluginName")),
        params_meta.and_then(|m| m.get("mcpPlugin")),
        params.get("plugin"),
        params.get("pluginName"),
    ]
    .into_iter()
    .flatten()
    .any(|v| !v.is_null())
}

/// Returns `true` when a `session/request_permission` payload unambiguously
/// identifies a non-plugin user MCP server in
/// [`crate::ALLOWED_USER_MCP_SERVERS`] (currently `["hindsight"]`,
/// user decision 2026-12-18). Plugin tool calls (such as `mcode-browser`) and
/// conflicting or ambiguous payloads always return `false`.
fn is_reviewer_allowed_user_mcp_tool_call(params: &Value) -> bool {
    let Some(tool_call) = params.get("toolCall").and_then(Value::as_object) else {
        return false;
    };
    if has_plugin_marker(params, tool_call) {
        return false;
    }
    if let Some(kind) = tool_call.get("kind").and_then(Value::as_str) {
        if matches!(
            kind.to_ascii_lowercase().as_str(),
            "edit" | "delete" | "move"
        ) {
            return false;
        }
    }
    if tool_call.get("name").and_then(Value::as_str) == Some("call_mcp_tool") {
        let ids = |v: Option<&Value>| -> Option<(String, String)> {
            let o = v?.as_object()?;
            let server = o.get("ServerName")?.as_str()?.to_owned();
            let tool = o.get("ToolName")?.as_str()?.to_owned();
            Some((server, tool))
        };
        let Some((server, tool)) = ids(tool_call.get("rawInput")) else {
            return false;
        };
        if !crate::is_allowed_user_mcp_server(&server)
            || tool.is_empty()
            || !tool
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return false;
        }
        if let Some(args) = tool_call.get("args").filter(|v| !v.is_null()) {
            if ids(Some(args)).as_ref() != Some(&(server, tool.clone())) {
                return false;
            }
        }
        return match tool_call.get("title") {
            None | Some(Value::Null) => true,
            Some(t) => t.as_str() == Some(format!("MCP Tool {tool}").as_str()),
        };
    }

    let tc_meta = tool_call.get("_meta").and_then(Value::as_object);
    let params_meta = params.get("_meta").and_then(Value::as_object);
    let tc_mcp = tc_meta
        .and_then(|m| m.get("mcp"))
        .and_then(Value::as_object);
    let params_mcp = params_meta
        .and_then(|m| m.get("mcp"))
        .and_then(Value::as_object);
    let tc_claude_code = tc_meta
        .and_then(|m| m.get("claudeCode"))
        .and_then(Value::as_object);
    let params_claude_code = params_meta
        .and_then(|m| m.get("claudeCode"))
        .and_then(Value::as_object);
    let raw_input = tool_call.get("rawInput").and_then(Value::as_object);
    let args = tool_call.get("args").and_then(Value::as_object);

    let mut matched_server: Option<&'static str> = None;
    let mut record_server = |server: &str| -> bool {
        let Some(allowed) = crate::ALLOWED_USER_MCP_SERVERS
            .iter()
            .copied()
            .find(|&s| s == server)
        else {
            return false;
        };
        if let Some(prev) = matched_server {
            if prev != allowed {
                return false;
            }
        } else {
            matched_server = Some(allowed);
        }
        true
    };

    let server_candidates = [
        tc_meta.and_then(|m| m.get("mcpServer")),
        tc_meta.and_then(|m| m.get("serverName")),
        tc_meta.and_then(|m| m.get("server")),
        tc_mcp.and_then(|m| m.get("server")),
        tc_mcp.and_then(|m| m.get("serverName")),
        tool_call.get("mcpServer"),
        tool_call.get("serverName"),
        tool_call.get("server"),
        params_meta.and_then(|m| m.get("mcpServer")),
        params_meta.and_then(|m| m.get("serverName")),
        params_meta.and_then(|m| m.get("server")),
        params_mcp.and_then(|m| m.get("server")),
        params_mcp.and_then(|m| m.get("serverName")),
        params.get("mcpServer"),
        params.get("serverName"),
        params.get("server"),
        raw_input.and_then(|m| m.get("ServerName")),
        raw_input.and_then(|m| m.get("serverName")),
        raw_input.and_then(|m| m.get("mcpServer")),
        args.and_then(|m| m.get("ServerName")),
        args.and_then(|m| m.get("serverName")),
        args.and_then(|m| m.get("mcpServer")),
    ];
    for candidate in server_candidates.into_iter().flatten() {
        if candidate.is_null() {
            continue;
        }
        let Some(server) = candidate.as_str() else {
            return false;
        };
        if !record_server(server) {
            return false;
        }
    }

    let tool_name_candidates = [
        tool_call.get("toolName"),
        tool_call.get("name"),
        tc_meta.and_then(|m| m.get("toolName")),
        tc_meta.and_then(|m| m.get("name")),
        tc_claude_code.and_then(|m| m.get("toolName")),
        tc_mcp.and_then(|m| m.get("toolName")),
        tc_mcp.and_then(|m| m.get("name")),
        tc_mcp.and_then(|m| m.get("tool")),
        params_meta.and_then(|m| m.get("toolName")),
        params_meta.and_then(|m| m.get("name")),
        params_claude_code.and_then(|m| m.get("toolName")),
        params_mcp.and_then(|m| m.get("toolName")),
        params_mcp.and_then(|m| m.get("name")),
        params_mcp.and_then(|m| m.get("tool")),
    ];
    for candidate in tool_name_candidates.into_iter().flatten() {
        if let Some(name) = candidate.as_str() {
            if has_any_mcp_tool_prefix(name) {
                let Some(server) = extract_mcp_server_from_tool_name(name) else {
                    return false;
                };
                if !record_server(server) {
                    return false;
                }
            }
        }
    }

    if let Some(title) = tool_call.get("title").and_then(Value::as_str) {
        if let Some(raw_tok) = title.trim().split([' ', '(']).next() {
            let tok = raw_tok.trim_end_matches(':');
            if has_any_mcp_tool_prefix(tok) {
                let Some(server) = extract_mcp_server_from_tool_name(tok) else {
                    return false;
                };
                if !record_server(server) {
                    return false;
                }
            }
        }
    }

    matched_server.is_some()
}

/// Returns `true` when a `session/request_permission` payload belongs to a
/// non-host MCP server or plugin (for example `mcode`'s bundled `mcode-browser`
/// plugin). Used by `PermissionPolicy::Reviewer` so a non-host MCP tool whose
/// `kind` is `fetch`, `execute`, or `read` is refused with `reject_once_or_cancel`
/// rather than allowed as a built-in read/shell/fetch tool.
fn is_non_host_mcp_tool_call(params: &Value) -> bool {
    let Some(tool_call) = params.get("toolCall").and_then(Value::as_object) else {
        return false;
    };
    if tool_call.get("name").and_then(Value::as_str) == Some("call_mcp_tool") {
        return !is_host_mcp_tool_call(params);
    }
    let tc_meta = tool_call.get("_meta").and_then(Value::as_object);
    let params_meta = params.get("_meta").and_then(Value::as_object);
    let tc_mcp = tc_meta
        .and_then(|m| m.get("mcp"))
        .and_then(Value::as_object);
    let params_mcp = params_meta
        .and_then(|m| m.get("mcp"))
        .and_then(Value::as_object);
    let tc_claude_code = tc_meta
        .and_then(|m| m.get("claudeCode"))
        .and_then(Value::as_object);
    let params_claude_code = params_meta
        .and_then(|m| m.get("claudeCode"))
        .and_then(Value::as_object);
    let raw_input = tool_call.get("rawInput").and_then(Value::as_object);
    let args = tool_call.get("args").and_then(Value::as_object);

    if (tc_meta
        .and_then(|m| m.get("mcp"))
        .is_some_and(|v| !v.is_null())
        || params_meta
            .and_then(|m| m.get("mcp"))
            .is_some_and(|v| !v.is_null()))
        && !is_host_mcp_tool_call(params)
    {
        return true;
    }

    if has_plugin_marker(params, tool_call) && !is_host_mcp_tool_call(params) {
        return true;
    }

    let server_candidates = [
        tc_meta.and_then(|m| m.get("mcpServer")),
        tc_meta.and_then(|m| m.get("serverName")),
        tc_meta.and_then(|m| m.get("server")),
        tc_mcp.and_then(|m| m.get("server")),
        tc_mcp.and_then(|m| m.get("serverName")),
        tool_call.get("mcpServer"),
        tool_call.get("serverName"),
        tool_call.get("server"),
        params_meta.and_then(|m| m.get("mcpServer")),
        params_meta.and_then(|m| m.get("serverName")),
        params_meta.and_then(|m| m.get("server")),
        params_mcp.and_then(|m| m.get("server")),
        params_mcp.and_then(|m| m.get("serverName")),
        params.get("mcpServer"),
        params.get("serverName"),
        params.get("server"),
        raw_input.and_then(|m| m.get("ServerName")),
        raw_input.and_then(|m| m.get("serverName")),
        raw_input.and_then(|m| m.get("mcpServer")),
        args.and_then(|m| m.get("ServerName")),
        args.and_then(|m| m.get("serverName")),
        args.and_then(|m| m.get("mcpServer")),
    ];
    for candidate in server_candidates.into_iter().flatten() {
        if candidate.is_null() {
            continue;
        }
        if candidate.as_str() != Some("host") {
            return true;
        }
    }

    let tool_name_candidates = [
        tool_call.get("toolName"),
        tool_call.get("name"),
        tc_meta.and_then(|m| m.get("toolName")),
        tc_meta.and_then(|m| m.get("name")),
        tc_claude_code.and_then(|m| m.get("toolName")),
        tc_mcp.and_then(|m| m.get("toolName")),
        tc_mcp.and_then(|m| m.get("name")),
        tc_mcp.and_then(|m| m.get("tool")),
        params_meta.and_then(|m| m.get("toolName")),
        params_meta.and_then(|m| m.get("name")),
        params_claude_code.and_then(|m| m.get("toolName")),
        params_mcp.and_then(|m| m.get("toolName")),
        params_mcp.and_then(|m| m.get("name")),
        params_mcp.and_then(|m| m.get("tool")),
    ];
    for candidate in tool_name_candidates.into_iter().flatten() {
        if let Some(name) = candidate.as_str() {
            if has_any_mcp_tool_prefix(name) && strip_host_mcp_tool_prefix(name).is_none() {
                return true;
            }
        }
    }

    if let Some(title) = tool_call.get("title").and_then(Value::as_str) {
        if title_mcp_tool_name(title).is_some() && !is_host_mcp_tool_call(params) {
            return true;
        }
        if let Some(raw_tok) = title.trim().split([' ', '(']).next() {
            let tok = raw_tok.trim_end_matches(':');
            if has_any_mcp_tool_prefix(tok) && strip_host_mcp_tool_prefix(tok).is_none() {
                return true;
            }
        }
    }
    false
}

fn is_reviewer_allowed_tool_call(params: &Value) -> bool {
    let Some(kind) = params["toolCall"]["kind"].as_str() else {
        return false;
    };
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "read" | "search" | "think" | "execute" | "fetch"
    )
}

/// The answer to a `session/request_permission` request under `policy`,
/// enforcing worktree containment for `edit`/`delete`/`move` tool calls when
/// `worktree` is provided.
pub fn permission_answer_for_worktree(
    params: &Value,
    policy: PermissionPolicy,
    worktree: Option<&Path>,
) -> Value {
    match policy {
        PermissionPolicy::DenyAll => json!({"outcome": {"outcome": "cancelled"}}),
        PermissionPolicy::HostToolsOnly => {
            if is_host_mcp_tool_call(params) {
                allow_once_or_cancel(params)
            } else {
                reject_once_or_cancel_for_host_tools_only(params)
            }
        }
        PermissionPolicy::Reviewer => {
            if is_host_mcp_tool_call(params)
                || is_reviewer_allowed_user_mcp_tool_call(params)
                || (!is_non_host_mcp_tool_call(params) && is_reviewer_allowed_tool_call(params))
            {
                allow_once_or_cancel(params)
            } else {
                reject_once_or_cancel(params)
            }
        }
        PermissionPolicy::Worker => {
            if worktree.is_some_and(|wt| is_outside_worktree_edit(params, wt)) {
                reject_once_or_cancel(params)
            } else {
                allow_once_or_cancel(params)
            }
        }
    }
}

/// The answer to a `session/request_permission` request under `policy`.
pub fn permission_answer_with_policy(params: &Value, policy: PermissionPolicy) -> Value {
    permission_answer_for_worktree(params, policy, None)
}

/// The answer to a `session/request_permission` request: allow this call once,
/// or cancel when the agent offers no one-time allow.
pub fn permission_answer(params: &Value) -> Value {
    permission_answer_with_policy(params, PermissionPolicy::Worker)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProcessTreeMode {
    Isolated,
    InheritParent,
}

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    child: Option<ManagedChild>,
}

/// Cooperative cancellation handle for a running ACP bridge subprocess.
#[derive(Clone, Default)]
pub struct BridgeCancel(Arc<Mutex<CancelState>>);

impl BridgeCancel {
    /// Creates a fresh cancellation handle.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the bridge cancelled and kills the active child process tree if
    /// running.
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.cancelled = true;
        if let Some(child) = state.child.as_mut() {
            child.kill_tree();
        }
    }

    /// Returns whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).cancelled
    }

    fn register_child(&self, mut child: ManagedChild) -> Result<(), BridgeError> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled {
            drop(state);
            child.kill_and_wait();
            return Err(BridgeError::Other("agy acp cancelled".to_owned()));
        }
        state.child = Some(child);
        Ok(())
    }

    fn take_and_reap(&self) {
        let child = {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            state.child.take()
        };
        if let Some(mut child) = child {
            child.kill_and_wait();
        }
    }
}

/// Bounds and cancellation controls for [`run_bridge_with_control`].
#[derive(Clone, Default)]
pub struct BridgeControl {
    pub timeout: Option<Duration>,
    pub cancel: Option<BridgeCancel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RpcCode {
    Absent,
    Int(i64),
    NonInt,
}

enum BridgeError {
    Rpc {
        method: String,
        code: RpcCode,
        message: String,
    },
    MissingSession(String),
    Other(String),
}

impl BridgeError {
    fn into_message(self) -> String {
        match self {
            Self::Rpc {
                method, message, ..
            } => format!("{method}: {message}"),
            Self::MissingSession(msg) | Self::Other(msg) => msg,
        }
    }
}

fn redact_text(input: &str, token: Option<&str>) -> String {
    let Some(secret) = token.filter(|t| !t.is_empty()) else {
        return input.to_owned();
    };
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(secret) {
        out.push_str(&rest[..idx]);
        out.push_str(REDACTED);
        rest = &rest[idx + secret.len()..];
    }
    out.push_str(rest);
    out
}

fn longest_prefix_suffix(text: &str, secret: &str) -> usize {
    let max_len = text.len().min(secret.len().saturating_sub(1));
    for len in (1..=max_len).rev() {
        if secret.is_char_boundary(len) && text.ends_with(&secret[..len]) {
            return len;
        }
    }
    0
}

struct StreamRedactor {
    secret: Option<String>,
    pending: String,
}

impl StreamRedactor {
    fn new(token: Option<&str>) -> Self {
        Self {
            secret: token.filter(|t| !t.is_empty()).map(str::to_owned),
            pending: String::new(),
        }
    }

    fn push(&mut self, chunk: &str) -> String {
        let Some(secret) = self.secret.as_deref() else {
            return chunk.to_owned();
        };
        self.pending.push_str(chunk);
        let mut ready = String::new();
        let mut search_from = 0usize;
        while let Some(rel_idx) = self.pending[search_from..].find(secret) {
            let match_start = search_from + rel_idx;
            ready.push_str(&self.pending[search_from..match_start]);
            ready.push_str(REDACTED);
            search_from = match_start + secret.len();
        }
        if search_from > 0 {
            self.pending.drain(..search_from);
        }
        let hold = longest_prefix_suffix(&self.pending, secret);
        let flush_end = self.pending.len() - hold;
        if flush_end > 0 {
            ready.push_str(&self.pending[..flush_end]);
            self.pending.drain(..flush_end);
        }
        ready
    }

    fn flush(&mut self) -> String {
        let Some(secret) = self.secret.as_deref() else {
            return std::mem::take(&mut self.pending);
        };
        let tail = std::mem::take(&mut self.pending);
        redact_text(&tail, Some(secret))
    }
}

/// Returns `true` only when a `session/load` JSON-RPC error has an allowed code
/// and its top-level `message` unambiguously states that the requested session
/// does not exist. Arbitrary `error.data` diagnostics and auth/permission/
/// rate-limit/protocol/transient codes never qualify.
pub fn is_missing_session_rpc_error(code: Option<i64>, message: &str) -> bool {
    if !matches!(code, None | Some(-32000 | -32002 | -32602 | 404)) {
        return false;
    }
    let trimmed = message.trim();
    if trimmed.is_empty() || trimmed.contains(['\n', '\r']) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut s = lower.as_str();
    const WRAPPERS: &[&str] = &[
        "failed to load session:",
        "could not load session:",
        "unable to load session:",
        "session/load failed:",
        "session/load:",
        "invalid params:",
        "rpc error:",
        "error:",
    ];
    for _ in 0..2 {
        let before = s;
        for prefix in WRAPPERS {
            if let Some(rest) = s.strip_prefix(prefix) {
                s = rest.trim_start();
                break;
            }
        }
        if s == before {
            break;
        }
    }
    const PREFIX_PHRASES: &[&str] = &[
        "session_not_found",
        "session not found",
        "unknown session",
        "session does not exist",
        "no such session",
        "could not find session",
        "cannot find session",
        "unable to find session",
        "no session found",
        "thread_not_found",
        "thread not found",
        "unknown thread",
        "thread does not exist",
        "no such thread",
        "conversation not found",
        "conversation does not exist",
        "no such conversation",
        "no conversation found",
    ];
    for phrase in PREFIX_PHRASES {
        if let Some(rest) = s.strip_prefix(phrase) {
            if is_valid_missing_session_tail(rest) {
                return true;
            }
        }
    }
    matches_subject_missing_phrase(s)
}

fn is_valid_missing_session_tail(rest: &str) -> bool {
    if let Some(first) = rest.chars().next() {
        if first != ':' && first != '.' && !first.is_ascii_whitespace() {
            return false;
        }
    }
    let mut tail = rest.trim();
    if tail.is_empty() {
        return true;
    }
    if let Some(after_dot) = tail.strip_prefix('.') {
        return after_dot.trim().is_empty();
    }
    if let Some(after_colon) = tail.strip_prefix(':') {
        tail = after_colon.trim_start();
        if tail.is_empty() {
            return false;
        }
    }
    const TAIL_LABELS: &[&str] = &[
        "with session id",
        "with thread id",
        "with id",
        "for session id",
        "for thread id",
        "for session",
        "for thread",
        "for id",
        "session id",
        "thread id",
        "for",
        "id",
    ];
    for label in TAIL_LABELS {
        if let Some(after_label) = tail.strip_prefix(label) {
            let ok_sep = after_label
                .chars()
                .next()
                .is_some_and(|c| c == ':' || c.is_ascii_whitespace());
            if ok_sep {
                tail =
                    after_label.trim_start_matches(|c: char| c == ':' || c.is_ascii_whitespace());
                break;
            }
        }
    }
    let token = tail.trim_end_matches('.').trim();
    is_valid_session_id_token(token)
}

fn matches_subject_missing_phrase(s: &str) -> bool {
    const PREDICATES: &[&str] = &[
        "was not found",
        "is not found",
        "not found",
        "does not exist",
        "doesn't exist",
        "is unknown",
        "could not be found",
        "cannot be found",
    ];
    let mut rest = s;
    for prefix in ["the requested ", "requested ", "the "] {
        if let Some(after) = rest.strip_prefix(prefix) {
            rest = after;
            break;
        }
    }
    let Some(after_subject) = ["session", "thread", "conversation"]
        .iter()
        .find_map(|subj| rest.strip_prefix(subj))
    else {
        return false;
    };
    if !after_subject
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_whitespace())
    {
        return false;
    }
    let mut body = after_subject.trim_start();
    if let Some(after_id_kw) = body
        .strip_prefix("id:")
        .or_else(|| body.strip_prefix("id "))
    {
        let trimmed = after_id_kw.trim_start();
        let Some((id_tok, remaining)) = split_first_token(trimmed) else {
            return false;
        };
        if !is_valid_session_id_token(id_tok) {
            return false;
        }
        body = remaining.trim_start();
    } else if !PREDICATES.iter().any(|p| body.starts_with(p)) {
        let Some((id_tok, remaining)) = split_first_token(body) else {
            return false;
        };
        if !is_valid_session_id_token(id_tok) {
            return false;
        }
        body = remaining.trim_start();
    }
    let body = body.trim_end_matches('.').trim();
    PREDICATES.contains(&body)
}

fn split_first_token(s: &str) -> Option<(&str, &str)> {
    let idx = s
        .char_indices()
        .find(|(_, c)| c.is_ascii_whitespace())
        .map(|(i, _)| i)?;
    Some((&s[..idx], &s[idx..]))
}

fn is_valid_session_id_token(token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let (unquoted, quoted) = if let Some(inner) = token
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| token.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
        .or_else(|| token.strip_prefix('`').and_then(|s| s.strip_suffix('`')))
    {
        (inner, true)
    } else {
        (token, false)
    };
    if unquoted.is_empty() || unquoted.len() > 256 {
        return false;
    }
    if !unquoted
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
    {
        return false;
    }
    if !quoted {
        const DISALLOWED_WORDS: &[&str] = &[
            "auth",
            "authentication",
            "unauthorized",
            "unauthenticated",
            "forbidden",
            "denied",
            "permission",
            "timeout",
            "timedout",
            "unavailable",
            "throttled",
            "ratelimit",
            "rate_limit",
            "rate-limit",
            "quota",
            "transient",
            "internal",
            "protocol",
            "error",
            "failed",
            "failure",
            "invalid",
            "401",
            "403",
            "429",
            "500",
            "502",
            "503",
            "504",
        ];
        if DISALLOWED_WORDS.contains(&unquoted) {
            return false;
        }
    }
    true
}

struct Session {
    agent: AcpAgent,
    stdin_tx: Option<Sender<String>>,
    lines: Option<Receiver<String>>,
    writer_thread: Option<JoinHandle<()>>,
    reader_thread: Option<JoinHandle<()>>,
    join_threads: bool,
    next_id: u64,
    permission_policy: PermissionPolicy,
    /// Set for a confined one-shot. It has no host MCP server, so a request for
    /// any MCP tool is refused even where the policy would allow it.
    refuse_mcp_tools: bool,
    worktree: PathBuf,
    active_session_id: Option<String>,
    denied_tools: Vec<String>,
    emitted_agent_text: bool,
    token: Option<String>,
    text_redactor: StreamRedactor,
    thought_redactor: StreamRedactor,
    cancel: BridgeCancel,
    deadline: Option<Instant>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stdin_tx.take();
        self.lines.take();
        self.cancel.take_and_reap();
        if self.join_threads {
            if let Some(handle) = self.writer_thread.take() {
                let _ = handle.join();
            }
            if let Some(handle) = self.reader_thread.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Session {
    fn check_bounds(&self, method: &str) -> Result<(), BridgeError> {
        let label = self.agent.as_str();
        if self.cancel.is_cancelled() {
            return Err(BridgeError::Other(format!("{label} acp cancelled")));
        }
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(BridgeError::Other(format!(
                "{label} acp timed out during {method}"
            )));
        }
        Ok(())
    }

    fn send(&mut self, message: &Value) -> Result<(), BridgeError> {
        let mut line = message.to_string();
        line.push('\n');
        let label = self.agent.as_str();
        let Some(tx) = self.stdin_tx.as_ref() else {
            return Err(BridgeError::Other(format!("{label} acp closed its input")));
        };
        tx.send(line)
            .map_err(|_| BridgeError::Other(format!("{label} acp closed its input")))
    }

    /// Sends a request and serves the agent's own requests and updates until
    /// the matching response arrives.
    fn call(
        &mut self,
        method: &str,
        params: Value,
        out: &mut impl Write,
    ) -> Result<Value, BridgeError> {
        self.call_with(method, params, out, true)
    }

    /// `session/load` replays the whole conversation as updates before it
    /// answers; those are history, not this turn's output, so they are not
    /// printed (`print_updates == false`).
    fn call_with(
        &mut self,
        method: &str,
        params: Value,
        out: &mut impl Write,
        print_updates: bool,
    ) -> Result<Value, BridgeError> {
        self.check_bounds(method)?;
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            self.check_bounds(method)?;
            let label = self.agent.as_str();
            let wait = match self.deadline {
                Some(deadline) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(BridgeError::Other(format!(
                            "{label} acp timed out during {method}"
                        )));
                    }
                    deadline.saturating_duration_since(now).min(POLL_INTERVAL)
                }
                None => POLL_INTERVAL,
            };
            let recv = match self.lines.as_ref() {
                Some(lines) => lines.recv_timeout(wait),
                None => {
                    self.check_bounds(method)?;
                    return Err(BridgeError::Other(format!(
                        "{label} acp exited during {method}"
                    )));
                }
            };
            let line = match recv {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    self.check_bounds(method)?;
                    return Err(BridgeError::Other(format!(
                        "{label} acp exited during {method}"
                    )));
                }
            };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match (message.get("id"), message["method"].as_str()) {
                (Some(got), None) if got.as_u64() == Some(id) => {
                    if let Some(error) = message.get("error") {
                        let code = match error.get("code") {
                            None | Some(Value::Null) => RpcCode::Absent,
                            Some(v) => v.as_i64().map_or(RpcCode::NonInt, RpcCode::Int),
                        };
                        let text = error["message"]
                            .as_str()
                            .unwrap_or("request failed")
                            .to_owned();
                        return Err(BridgeError::Rpc {
                            method: method.to_owned(),
                            code,
                            message: text,
                        });
                    }
                    if print_updates {
                        let text_tail = self.text_redactor.flush();
                        if !text_tail.is_empty() {
                            self.emitted_agent_text = true;
                            emit(
                                out,
                                &json!({"event": "text", "text": text_tail}),
                                self.token.as_deref(),
                            );
                        }
                        let thought_tail = self.thought_redactor.flush();
                        if !thought_tail.is_empty() {
                            emit(
                                out,
                                &json!({"event": "thought", "text": thought_tail}),
                                self.token.as_deref(),
                            );
                        }
                    }
                    return Ok(message["result"].clone());
                }
                (Some(request_id), Some(request)) => {
                    let reply = if request == "session/request_permission" {
                        let (answer, denied_label) = permission_decision_for_request(
                            method,
                            message.get("params"),
                            self.active_session_id.as_deref(),
                            self.permission_policy,
                            self.refuse_mcp_tools,
                            Some(&self.worktree),
                            self.token.as_deref(),
                        );
                        if let Some(label) = denied_label {
                            if self.denied_tools.len() < MAX_DENIED_TOOLS
                                && !self.denied_tools.contains(&label)
                            {
                                self.denied_tools.push(label);
                            }
                        }
                        json!({"jsonrpc": "2.0", "id": request_id, "result": answer})
                    } else {
                        json!({"jsonrpc": "2.0", "id": request_id, "error": {"code": -32601, "message": "not supported by the Polyclave host"}})
                    };
                    self.send(&reply)?;
                }
                (None, Some("session/update")) if print_updates => {
                    let update = &message["params"]["update"];
                    if let Some(text) = update["content"]["text"].as_str().filter(|t| !t.is_empty())
                    {
                        match update["sessionUpdate"].as_str() {
                            Some("agent_message_chunk") => {
                                let clean = self.text_redactor.push(text);
                                if !clean.is_empty() {
                                    self.emitted_agent_text = true;
                                    emit(
                                        out,
                                        &json!({"event": "text", "text": clean}),
                                        self.token.as_deref(),
                                    );
                                }
                            }
                            Some("agent_thought_chunk") => {
                                let clean = self.thought_redactor.push(text);
                                if !clean.is_empty() {
                                    emit(
                                        out,
                                        &json!({"event": "thought", "text": clean}),
                                        self.token.as_deref(),
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn emit(out: &mut impl Write, event: &Value, token: Option<&str>) {
    let serialized = redact_text(&event.to_string(), token);
    let _ = writeln!(out, "{serialized}");
    let _ = out.flush();
}

fn finish(
    out: &mut impl Write,
    error: Option<&str>,
    error_code: Option<&str>,
    token: Option<&str>,
) -> i32 {
    finish_turn(out, error, error_code, &[], token)
}

fn finish_turn(
    out: &mut impl Write,
    error: Option<&str>,
    error_code: Option<&str>,
    denied_tools: &[String],
    token: Option<&str>,
) -> i32 {
    let mut result = match error {
        None => json!({"status": "SUCCESS"}),
        Some(message) => {
            let clean = redact_text(message, token);
            match error_code {
                Some(code) => json!({"status": "ERROR", "code": code, "error": clean}),
                None => json!({"status": "ERROR", "error": clean}),
            }
        }
    };
    if !denied_tools.is_empty() {
        result["denied_tools"] = json!(denied_tools);
    }
    emit(out, &json!({"event": "result", "result": result}), token);
    i32::from(error.is_some())
}

fn spawn_with_control(
    opts: &AcpBridgeOptions,
    token: Option<&str>,
    cancel: BridgeCancel,
    deadline: Option<Instant>,
    mode: ProcessTreeMode,
    launch: Option<&OneShotLaunch>,
) -> Result<Session, BridgeError> {
    let label = opts.agent.as_str();
    if cancel.is_cancelled() {
        return Err(BridgeError::Other(format!("{label} acp cancelled")));
    }
    if deadline.is_some_and(|d| Instant::now() >= d) {
        return Err(BridgeError::Other(format!(
            "{label} acp timed out before start"
        )));
    }
    let mut command = match launch {
        Some(launch) => {
            let mut command = Command::new(&launch.program);
            command.args(&launch.args);
            // A confined one-shot gets the minimal Worker/Reviewer environment,
            // never the Hub's own, with its temp dir inside the per-call scratch.
            let mut env = base_environment();
            apply_temp_dir_env(&launch.scratch, &mut env, &[]).map_err(|_| {
                BridgeError::Other(format!("could not prepare the {label} acp temp dir"))
            })?;
            command.env_clear();
            command.envs(env);
            command
        }
        None => Command::new(&opts.executable),
    };
    match opts.agent {
        AcpAgent::Agy => {
            command.arg("acp").arg("--gemini-dir").arg(&opts.data_dir);
            // A Worker (`worker`) or Reviewer (`reviewer`) Run always runs under the
            // host Seatbelt profile (decision 19). agy's own `--sandbox` cannot nest
            // inside it and writes profiles into the user's real home, which the host
            // profile denies, so its shell tool would fail. Hub and unconfined
            // one-shot launches keep it; a confined one-shot is under the host
            // profile too, so it drops it.
            if !matches!(
                opts.permission_policy,
                PermissionPolicy::Worker | PermissionPolicy::Reviewer
            ) && launch.is_none()
            {
                command.arg("--sandbox");
            }
            for dir in &opts.add_dirs {
                command.arg("--add-dir").arg(dir);
            }
            command
                .current_dir(&opts.cwd)
                .env("GEMINI_HOME", &opts.data_dir)
                .env("AGY_HOME", &opts.data_dir)
                .env_remove("POLYCLAVE_MCP_TOKEN");
            if opts.permission_policy == PermissionPolicy::Worker {
                let (start, end) = crate::dev_port_range_for_worktree(&opts.cwd);
                command
                    .env("POLYCLAVE_DEV_PORTS", format!("{start}-{end}"))
                    .env("PORT", start.to_string());
            }
        }
        AcpAgent::Mcode => {
            if std::fs::symlink_metadata(opts.cwd.join(".mcp.json")).is_ok() {
                return Err(BridgeError::Other(
                    "refusing to start mcode acp: worktree root contains .mcp.json".to_owned(),
                ));
            }
            if !crate::mcode::is_mcode_signed_in(&opts.data_dir) {
                return Err(BridgeError::Other(format!(
                    "mcode data directory is not signed in; run: MINIMAX_DATA_DIR={} mcode login",
                    opts.data_dir.display()
                )));
            }
            command.arg("acp");
            if matches!(
                opts.permission_policy,
                PermissionPolicy::Reviewer | PermissionPolicy::DenyAll
            ) {
                command.arg("--no-ptc");
            }
            command
                .current_dir(&opts.cwd)
                .env("MINIMAX_DATA_DIR", &opts.data_dir)
                .env_remove("MAVIS_DATA_DIR")
                .env_remove("MINIMAX_PROFILE")
                .env_remove("MAVIS_PROFILE")
                .env_remove("POLYCLAVE_MCP_TOKEN");
        }
    }
    // The agent inherits the turn marker from this process's environment, so the
    // turn's own sweep still finds it. This bridge is not the turn's owner and must
    // not sweep that scope when it tears its child down: doing so killed its own
    // supervisor, and in a test process it killed every sibling sharing the marker.
    let mut child = match mode {
        ProcessTreeMode::Isolated => ManagedChild::spawn(&mut command),
        ProcessTreeMode::InheritParent => ManagedChild::spawn_in_parent_group(&mut command),
    }
    .map_err(|_| BridgeError::Other(format!("could not start {label} acp")))?;
    let Some(mut stdin) = child.take_stdin() else {
        child.kill_and_wait();
        return Err(BridgeError::Other(format!("{label} acp has no input")));
    };
    let Some(stdout) = child.take_stdout() else {
        child.kill_and_wait();
        return Err(BridgeError::Other(format!("{label} acp has no output")));
    };
    cancel.register_child(child)?;
    let join_threads = cfg!(windows) || mode == ProcessTreeMode::Isolated;
    let (stdin_tx, stdin_rx) = mpsc::channel::<String>();
    let writer_thread = match std::thread::Builder::new()
        .name(format!("{label}-acp-stdin"))
        .spawn(move || {
            while let Ok(line) = stdin_rx.recv() {
                if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
                    break;
                }
            }
        }) {
        Ok(handle) => handle,
        Err(_) => {
            drop(stdin_tx);
            cancel.take_and_reap();
            return Err(BridgeError::Other(format!("could not start {label} acp")));
        }
    };
    let (tx, lines) = mpsc::channel();
    let reader_thread = match std::thread::Builder::new()
        .name(format!("{label}-acp-stdout"))
        .spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        }) {
        Ok(handle) => handle,
        Err(_) => {
            drop(stdin_tx);
            drop(lines);
            cancel.take_and_reap();
            if join_threads {
                let _ = writer_thread.join();
            }
            return Err(BridgeError::Other(format!("could not start {label} acp")));
        }
    };
    let effective_policy =
        if opts.mcp_url.is_none() && opts.permission_policy == PermissionPolicy::HostToolsOnly {
            PermissionPolicy::DenyAll
        } else {
            opts.permission_policy
        };
    Ok(Session {
        agent: opts.agent,
        stdin_tx: Some(stdin_tx),
        lines: Some(lines),
        writer_thread: Some(writer_thread),
        reader_thread: Some(reader_thread),
        join_threads,
        next_id: 0,
        permission_policy: effective_policy,
        refuse_mcp_tools: launch.is_some(),
        worktree: opts.cwd.clone(),
        active_session_id: None,
        denied_tools: Vec::new(),
        emitted_agent_text: false,
        token: token.filter(|t| !t.is_empty()).map(str::to_owned),
        text_redactor: StreamRedactor::new(token),
        thought_redactor: StreamRedactor::new(token),
        cancel,
        deadline,
    })
}

fn enforce_mcode_default_permission_mode(
    session: &mut Session,
    session_id: &str,
    session_meta: &Value,
    out: &mut impl Write,
) -> Result<(), BridgeError> {
    let config_id = if let Some(opts) = session_meta["configOptions"].as_array() {
        opts.iter()
            .find(|o| o["id"].as_str() == Some("permissionMode"))
            .and_then(|o| o["id"].as_str())
            .ok_or_else(|| {
                BridgeError::Other(
                    "mcode permission mode (permissionMode) is missing from session configOptions"
                        .to_owned(),
                )
            })?
            .to_owned()
    } else {
        "permissionMode".to_owned()
    };

    let resp = session
        .call(
            "session/set_config_option",
            json!({
                "sessionId": session_id,
                "configId": config_id,
                "value": "default",
            }),
            out,
        )
        .map_err(|err| {
            BridgeError::Other(format!(
                "failed to set mcode permission mode (permissionMode) to default: {}",
                err.into_message()
            ))
        })?;

    let current = resp["configOptions"]
        .as_array()
        .and_then(|opts| {
            opts.iter()
                .find(|o| o["id"].as_str() == Some("permissionMode"))
        })
        .and_then(|o| o["currentValue"].as_str().or_else(|| o["value"].as_str()))
        .or_else(|| {
            if resp.get("configOptions").is_none() {
                resp["currentValue"]
                    .as_str()
                    .or_else(|| resp["value"].as_str())
            } else {
                None
            }
        });

    match current {
        Some("default") => Ok(()),
        Some(other) => Err(BridgeError::Other(format!(
            "mcode permission mode (permissionMode) is {other:?}, expected \"default\""
        ))),
        None => Err(BridgeError::Other(
            "mcode permission mode (permissionMode) returned no current value; refusing to prompt"
                .to_owned(),
        )),
    }
}

fn select_reasoning_config_id(session_meta: &Value) -> &str {
    session_meta["configOptions"]
        .as_array()
        .and_then(|opts| {
            opts.iter().find(|o| {
                matches!(
                    o["category"].as_str(),
                    Some("thought_level" | "reasoning" | "reasoning_effort")
                ) || matches!(
                    o["id"].as_str(),
                    Some("reasoning_effort" | "thought_level" | "reasoning" | "effort")
                )
            })
        })
        .and_then(|o| o["id"].as_str())
        .unwrap_or("reasoning_effort")
}

fn drive_with_control(
    opts: &AcpBridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
    control: BridgeControl,
    mode: ProcessTreeMode,
    launch: Option<&OneShotLaunch>,
) -> (Result<(), BridgeError>, Vec<String>) {
    let mut denied_tools = Vec::new();
    let res = drive_session(
        opts,
        prompt,
        token,
        out,
        control,
        mode,
        launch,
        &mut denied_tools,
    );
    (res, denied_tools)
}

#[allow(clippy::too_many_arguments)]
fn drive_session(
    opts: &AcpBridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
    control: BridgeControl,
    mode: ProcessTreeMode,
    launch: Option<&OneShotLaunch>,
    denied_tools: &mut Vec<String>,
) -> Result<(), BridgeError> {
    let mcp = match (opts.mcp_url.as_deref(), token.filter(|t| !t.is_empty())) {
        (Some(url), Some(tok)) => host_mcp_servers(url, tok),
        (Some(_), None) => {
            return Err(BridgeError::Other(
                "the host MCP token is missing".to_owned(),
            ));
        }
        (None, _) => json!([]),
    };
    if let Some(resume_id) = opts.resume.as_deref() {
        if !is_valid_session_id(resume_id) {
            return Err(BridgeError::Other(
                "resume session id is invalid".to_owned(),
            ));
        }
    }
    let cancel = control.cancel.unwrap_or_default();
    let deadline = control.timeout.map(|duration| {
        Instant::now()
            .checked_add(duration)
            .unwrap_or_else(Instant::now)
    });
    let mut session = spawn_with_control(opts, token, cancel, deadline, mode, launch)?;
    session.call(
        "initialize",
        json!({"protocolVersion": 1, "clientCapabilities": {}}),
        out,
    )?;
    let cwd = opts.cwd.to_string_lossy().into_owned();
    let loaded = match &opts.resume {
        Some(id) => match session.call_with(
            "session/load",
            json!({"sessionId": id, "cwd": cwd, "mcpServers": mcp}),
            out,
            false,
        ) {
            Ok(meta) => {
                validate_loaded_session_id(&meta, id)?;
                Some((id.clone(), meta))
            }
            Err(BridgeError::Rpc {
                code: code @ (RpcCode::Absent | RpcCode::Int(_)),
                message,
                ..
            }) if is_missing_session_rpc_error(
                match code {
                    RpcCode::Int(n) => Some(n),
                    RpcCode::Absent | RpcCode::NonInt => None,
                },
                &message,
            ) =>
            {
                if opts.strict_resume {
                    return Err(BridgeError::MissingSession(format!(
                        "session/load: {message}"
                    )));
                }
                None
            }
            Err(err) => return Err(err),
        },
        None => None,
    };
    let (id, session_meta) = match loaded {
        Some((id, meta)) => (id, meta),
        None => {
            let created =
                session.call("session/new", json!({"cwd": cwd, "mcpServers": mcp}), out)?;
            let id = validated_created_session_id(&created)?;
            (id, created)
        }
    };
    session.active_session_id = Some(id.clone());
    if opts.agent == AcpAgent::Mcode {
        enforce_mcode_default_permission_mode(&mut session, &id, &session_meta, out)?;
    }
    emit(
        out,
        &json!({"event": "init", "conversation_id": redact_text(&id, token)}),
        token,
    );
    if let Some(model) = &opts.model {
        session.call(
            "session/set_model",
            json!({"sessionId": id, "modelId": model}),
            out,
        )?;
    }
    if let Some(effort) = &opts.reasoning_effort {
        let config_id = select_reasoning_config_id(&session_meta).to_owned();
        session.call(
            "session/set_config_option",
            json!({"sessionId": id, "configId": config_id, "value": effort}),
            out,
        )?;
    }
    if !is_valid_session_id(&id) || session.active_session_id.as_deref() != Some(id.as_str()) {
        return Err(BridgeError::Other(
            "active session id is invalid before prompting".to_owned(),
        ));
    }
    let prompt_result = session.call(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": prompt}]}),
        out,
    );
    *denied_tools = std::mem::take(&mut session.denied_tools);
    let done = prompt_result?;
    let label = opts.agent.as_str();
    match done["stopReason"].as_str() {
        Some("end_turn") => {
            if !session.emitted_agent_text && !denied_tools.is_empty() {
                let denied = denied_tools.join(", ");
                emit(
                    out,
                    &json!({
                        "event": "text",
                        "text": format!(
                            "Polyclave denied: {denied}. The agent ended its turn without a reply."
                        )
                    }),
                    token,
                );
            }
            Ok(())
        }
        Some(other) => Err(BridgeError::Other(format!("{label} stopped: {other}"))),
        None => Err(BridgeError::Other(format!(
            "{label} returned no stop reason"
        ))),
    }
}

/// Entry point for `polyclaved __agy-acp-bridge ...`; returns the exit code.
pub fn agy_acp_bridge_main(args: &[OsString]) -> i32 {
    let mut out = std::io::stdout();
    let Some(opts) = parse_acp_bridge_args(args) else {
        return finish(&mut out, Some("invalid acp bridge arguments"), None, None);
    };
    let token = if opts.mcp_url.is_some() {
        match std::env::var("POLYCLAVE_MCP_TOKEN") {
            Ok(t) if !t.is_empty() => Some(t),
            _ => {
                return finish(&mut out, Some("the host MCP token is missing"), None, None);
            }
        }
    } else {
        None
    };
    let mut prompt = String::new();
    if std::io::stdin().read_to_string(&mut prompt).is_err() || prompt.trim().is_empty() {
        return finish(
            &mut out,
            Some("the prompt is missing"),
            None,
            token.as_deref(),
        );
    }
    run_acp_bridge_with_mode(
        &opts,
        &prompt,
        token.as_deref(),
        &mut out,
        BridgeControl::default(),
        ProcessTreeMode::InheritParent,
    )
}

/// Runs one turn through `agy acp` and prints `parse_agy` lines to `out`,
/// ending with a `result` line; returns the exit code.
pub fn run_bridge(
    opts: &BridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
) -> i32 {
    run_bridge_with_control(opts, prompt, token, out, BridgeControl::default())
}

/// Runs one turn through `agy acp` with timeout and cooperative cancellation
/// controls; returns the exit code.
pub fn run_bridge_with_control(
    opts: &BridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
    control: BridgeControl,
) -> i32 {
    run_acp_bridge_with_control(&AcpBridgeOptions::from(opts), prompt, token, out, control)
}

/// Runs one turn through `agy acp` or `mcode acp` and prints `parse_agy` lines
/// to `out`, ending with a `result` line; returns the exit code.
pub fn run_acp_bridge(
    opts: &AcpBridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
) -> i32 {
    run_acp_bridge_with_control(opts, prompt, token, out, BridgeControl::default())
}

/// Runs one turn through `agy acp` or `mcode acp` with timeout and cooperative
/// cancellation controls; returns the exit code.
pub fn run_acp_bridge_with_control(
    opts: &AcpBridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
    control: BridgeControl,
) -> i32 {
    run_acp_bridge_with_mode(opts, prompt, token, out, control, ProcessTreeMode::Isolated)
}

/// Runs one turn through `agy acp` or `mcode acp` for a one-shot review or
/// council seat, starting the agent through `launch`, the host's confined
/// launch; prints `parse_agy` lines to `out`, ending with a `result` line;
/// returns the exit code.
///
/// The caller must have obtained `launch` from the host's
/// [`OneShotIsolation`]; without one the agent must not be started.
pub fn run_acp_one_shot_bridge(
    opts: &AcpBridgeOptions,
    prompt: &str,
    out: &mut impl Write,
    control: BridgeControl,
    launch: &OneShotLaunch,
) -> i32 {
    run_acp_bridge_with_launch(
        opts,
        prompt,
        None,
        out,
        control,
        ProcessTreeMode::Isolated,
        Some(launch),
    )
}

fn run_acp_bridge_with_mode(
    opts: &AcpBridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
    control: BridgeControl,
    mode: ProcessTreeMode,
) -> i32 {
    run_acp_bridge_with_launch(opts, prompt, token, out, control, mode, None)
}

fn run_acp_bridge_with_launch(
    opts: &AcpBridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
    control: BridgeControl,
    mode: ProcessTreeMode,
    launch: Option<&OneShotLaunch>,
) -> i32 {
    let (res, denied) = drive_with_control(opts, prompt, token, out, control, mode, launch);
    match res {
        Ok(()) => finish_turn(out, None, None, &denied, token),
        Err(BridgeError::MissingSession(message)) => {
            let code = Some(SESSION_NOT_FOUND_CODE);
            finish_turn(out, Some(&message), code, &denied, token)
        }
        Err(err) => {
            let message = err.into_message();
            finish_turn(out, Some(&message), None, &denied, token)
        }
    }
}
