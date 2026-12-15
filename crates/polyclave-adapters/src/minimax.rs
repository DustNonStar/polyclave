//! Minimal MiniMax `mmx` CLI text runner (M00).

use polyclave_os::{kill_process_tree, process_identity, ProcessIdentity};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// Serialize `Command::spawn` (which creates pipes and calls `fork`/`exec` on Unix
// when `process_group(0)` is set) so concurrent callers cannot inherit each other's
// pipe file descriptors before `FD_CLOEXEC` is applied.
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// A single chat message passed to `mmx text chat --messages-file -`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MmxMessage {
    pub role: String,
    pub content: String,
}

impl MmxMessage {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_owned(),
            content: content.into(),
        }
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_owned(),
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_owned(),
            content: content.into(),
        }
    }
}

/// Request parameters for [`run_text`].
#[derive(Clone, Debug)]
pub struct MmxTextRequest {
    /// Explicit path to the `mmx` binary (no `PATH` lookup is performed).
    pub binary: PathBuf,
    /// Explicit model identifier (e.g. `"MiniMax-M4"`).
    pub model: String,
    /// Messages serialized as JSON to `--messages-file -` on stdin.
    pub messages: Vec<MmxMessage>,
    /// Maximum tokens to generate (`--max-tokens`).
    pub max_tokens: u32,
    /// Host-enforced timeout (also passed as `--timeout <s>`).
    pub timeout: Duration,
    /// API region (`--region`, defaults to `"cn"`).
    pub region: String,
    /// Optional cancellation flag; when set, kills the process group and reaps it.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Extra environment variables for the spawned process (used by tests).
    pub env: Vec<(OsString, OsString)>,
}

impl MmxTextRequest {
    pub fn new(
        binary: impl Into<PathBuf>,
        model: impl Into<String>,
        messages: Vec<MmxMessage>,
    ) -> Self {
        Self {
            binary: binary.into(),
            model: model.into(),
            messages,
            max_tokens: 1024,
            timeout: Duration::from_secs(60),
            region: "cn".to_owned(),
            cancel: None,
            env: Vec::new(),
        }
    }
}

/// Token usage reported by `mmx text chat --output json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct MmxUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: Option<u64>,
    #[serde(default)]
    pub cache_read_input_tokens: Option<u64>,
}

/// Checked reply from a single `mmx text chat` invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MmxReply {
    pub text: String,
    pub requested_model: String,
    pub response_model: String,
    pub stop_reason: String,
    pub usage: MmxUsage,
}

/// Distinct failure modes for [`run_text`].
#[derive(Debug, thiserror::Error)]
pub enum MmxError {
    #[error("mmx authentication failed (exit 3)")]
    Auth,
    #[error(
        "mmx quota or rate limit exceeded (exit 4; HTTP 429 may be a rate limit or an exhausted plan)"
    )]
    Quota,
    #[error("mmx request timed out: {0}")]
    Timeout(String),
    #[error("mmx request cancelled")]
    Cancelled,
    #[error("mmx network error (exit 6)")]
    Network,
    #[error("mmx usage error: {0}")]
    Usage(String),
    #[error("mmx produced invalid output: {0}")]
    BadOutput(String),
    #[error("mmx model mismatch: requested {requested}, got {actual}")]
    ModelMismatch { requested: String, actual: String },
    #[error("mmx reply truncated (stop_reason={0})")]
    Truncated(String),
    #[error("mmx reply requested a tool call, but no tools are authorized")]
    ToolRequest,
    #[error("mmx exited with status {code:?}")]
    Exit { code: Option<i32> },
    #[error("mmx process I/O failed: {0}")]
    Io(#[from] io::Error),
}

#[derive(Deserialize)]
struct RawMmxResponse {
    model: Option<String>,
    content: Option<Vec<RawContentBlock>>,
    stop_reason: Option<String>,
    usage: Option<MmxUsage>,
}

#[derive(Deserialize)]
struct RawContentBlock {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

fn is_cancelled(flag: Option<&AtomicBool>) -> bool {
    flag.is_some_and(|c| c.load(Ordering::Acquire))
}

fn kill_and_reap(child: &mut Child, identity: Option<&ProcessIdentity>) {
    if let Some(id) = identity {
        let _ = kill_process_tree(id);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    pipe: Option<R>,
) -> std::thread::JoinHandle<io::Result<Vec<u8>>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(reader) = pipe {
            reader.take(MAX_OUTPUT_BYTES).read_to_end(&mut buf)?;
        }
        Ok(buf)
    })
}

/// Runs a single `mmx text chat` request with an explicit model and checked receipt.
///
/// Spawns `req.binary` directly without `PATH` lookup, writes `req.messages` JSON
/// to stdin (`--messages-file -`), enforces `req.timeout`, and kills/reaps the
/// process group on timeout or cancellation.
///
/// Note on flags: `mmx` 1.0.31 (`mmx-cli/dist/mmx.mjs`) checks
/// `if (e.quiet || o === "text") console.log(u); else console.log(O(f, o))`,
/// so passing `--quiet` suppresses `--output json` and prints plain text only.
/// `--quiet` is therefore omitted so `mmx` emits the full JSON receipt.
pub fn run_text(req: &MmxTextRequest) -> Result<MmxReply, MmxError> {
    if !req.binary.is_absolute() && req.binary.components().count() <= 1 {
        return Err(MmxError::Usage(
            "mmx binary must be an explicit path, not a bare command name".to_owned(),
        ));
    }
    if req.model.trim().is_empty() {
        return Err(MmxError::Usage("model must not be empty".to_owned()));
    }
    if req.messages.is_empty() {
        return Err(MmxError::Usage("messages must not be empty".to_owned()));
    }
    if req.max_tokens == 0 {
        return Err(MmxError::Usage(
            "max_tokens must be greater than 0".to_owned(),
        ));
    }
    if req.region.trim().is_empty() {
        return Err(MmxError::Usage("region must not be empty".to_owned()));
    }
    if is_cancelled(req.cancel.as_deref()) {
        return Err(MmxError::Cancelled);
    }

    let messages_json = serde_json::to_vec(&req.messages)
        .map_err(|e| MmxError::Usage(format!("failed to serialize messages: {e}")))?;

    let timeout_secs = req.timeout.as_secs().max(1);
    let mut cmd = Command::new(&req.binary);
    cmd.args([
        "text",
        "chat",
        "--model",
        &req.model,
        "--messages-file",
        "-",
        "--max-tokens",
        &req.max_tokens.to_string(),
        "--output",
        "json",
        "--non-interactive",
        "--no-color",
        "--timeout",
        &timeout_secs.to_string(),
        "--region",
        &req.region,
    ]);
    for (key, value) in &req.env {
        cmd.env(key, value);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = {
        let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        cmd.spawn()?
    };
    let identity = process_identity(child.id()).ok().flatten();

    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&messages_json);
        });
    }

    let stdout_handle = spawn_bounded_reader(child.stdout.take());
    let stderr_handle = spawn_bounded_reader(child.stderr.take());

    let deadline = Instant::now() + req.timeout;
    let status = loop {
        if is_cancelled(req.cancel.as_deref()) {
            kill_and_reap(&mut child, identity.as_ref());
            let _ = stdout_handle.join();
            let _ = stderr_handle.join();
            return Err(MmxError::Cancelled);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            kill_and_reap(&mut child, identity.as_ref());
            let _ = stdout_handle.join();
            let _ = stderr_handle.join();
            return Err(MmxError::Timeout("host timeout exceeded".to_owned()));
        }
        std::thread::park_timeout(POLL_INTERVAL);
    };

    let stdout = stdout_handle
        .join()
        .map_err(|_| io::Error::other("stdout reader thread panicked"))??;
    let _stderr = stderr_handle
        .join()
        .map_err(|_| io::Error::other("stderr reader thread panicked"))??;

    match status.code() {
        Some(0) => parse_mmx_response(&req.model, &stdout),
        Some(2) => Err(MmxError::Usage(
            "mmx rejected CLI arguments (exit 2)".to_owned(),
        )),
        Some(3) => Err(MmxError::Auth),
        Some(4) => Err(MmxError::Quota),
        Some(5) => Err(MmxError::Timeout(
            "mmx reported timeout (exit 5)".to_owned(),
        )),
        Some(6) => Err(MmxError::Network),
        Some(130) => Err(MmxError::Cancelled),
        code => Err(MmxError::Exit { code }),
    }
}

fn parse_mmx_response(requested_model: &str, stdout: &[u8]) -> Result<MmxReply, MmxError> {
    if stdout.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(MmxError::BadOutput("empty stdout".to_owned()));
    }
    let raw: RawMmxResponse = serde_json::from_slice(stdout)
        .map_err(|e| MmxError::BadOutput(format!("invalid JSON: {e}")))?;

    let response_model = raw
        .model
        .filter(|m| !m.trim().is_empty())
        .ok_or_else(|| MmxError::BadOutput("missing model field".to_owned()))?;

    let stop_reason = raw
        .stop_reason
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| MmxError::BadOutput("missing stop_reason field".to_owned()))?;

    let usage = raw
        .usage
        .ok_or_else(|| MmxError::BadOutput("missing usage field".to_owned()))?;

    let blocks = raw
        .content
        .ok_or_else(|| MmxError::BadOutput("missing content field".to_owned()))?;

    for block in &blocks {
        let kind = block
            .kind
            .as_deref()
            .ok_or_else(|| MmxError::BadOutput("content block missing type".to_owned()))?;
        if kind == "tool_use" || kind.ends_with("_tool_use") {
            return Err(MmxError::ToolRequest);
        }
    }
    if stop_reason == "tool_use" {
        return Err(MmxError::ToolRequest);
    }

    if response_model != requested_model {
        return Err(MmxError::ModelMismatch {
            requested: requested_model.to_owned(),
            actual: response_model,
        });
    }

    if stop_reason == "max_tokens" {
        return Err(MmxError::Truncated(stop_reason));
    }

    let mut text = String::new();
    let mut saw_text = false;
    for block in blocks {
        if block.kind.as_deref() == Some("text") {
            let chunk = block
                .text
                .ok_or_else(|| MmxError::BadOutput("text block missing text field".to_owned()))?;
            text.push_str(&chunk);
            saw_text = true;
        }
    }
    if !saw_text {
        return Err(MmxError::BadOutput(
            "response contained no text block".to_owned(),
        ));
    }

    Ok(MmxReply {
        text,
        requested_model: requested_model.to_owned(),
        response_model,
        stop_reason,
        usage,
    })
}
