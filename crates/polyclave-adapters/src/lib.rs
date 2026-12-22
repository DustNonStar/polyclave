//! Vendor protocol adapters. Git verification is supplied by the host, not a vendor.
pub mod acp;
mod agy;
mod claude;
mod codex;
mod dsh;
mod managed_login;
mod mcode;
pub mod mcp;
pub mod minimax;
mod private_copy;

pub use agy::{agy_acp_reviewer, agy_acp_worker, parse_agy};
pub use claude::{
    claude_args, claude_effort_args, claude_reviewer, claude_reviewer_args, claude_worker,
    default_worker_isolation, parse_claude, sync_claude_session_for_worktree,
};
#[cfg(target_os = "macos")]
pub use claude::{HostCheckSandboxPaths, MacosSeatbeltIsolation};
pub use codex::{
    codex_args, codex_effort_args, codex_reviewer, codex_reviewer_args, codex_reviewer_from,
    codex_worker, codex_worker_from, parse_codex,
};
pub use dsh::{
    dsh_args, dsh_args_with_patch, dsh_args_with_patches, dsh_final_completed,
    dsh_final_failure_text, dsh_model_override, dsh_reviewer, dsh_reviewer_args_with_patches,
    dsh_reviewer_from, dsh_split_provider_model, dsh_user_headless_patch,
    dsh_user_headless_patch_from, dsh_worker, dsh_worker_from, parse_dsh, render_dsh_patch_yaml,
    render_dsh_patch_yaml_for_profile, render_dsh_patch_yaml_with_effort,
};
pub use mcode::{
    ensure_mcode_reviewer_config, is_mcode_signed_in, mcode_acp_reviewer, mcode_acp_worker,
    mcode_active_dir, mcode_data_dir, mcode_reviewer_data_dir, MCODE_REVIEWER_CONFIG_YAML,
};
pub use minimax::{run_text, MmxError, MmxMessage, MmxReply, MmxTextRequest, MmxUsage};

use polyclave_os::{
    canonical_real_path, create_private_dir, prepare_isolated_link, private_fs::Dir,
    write_private_file,
};
use polyclave_proto::{ReasoningEffort, Vendor};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Scoped handling of private CLI and provider output.
pub mod output;

pub const ALL_VENDORS: [Vendor; 4] = [Vendor::Codex, Vendor::Claude, Vendor::Agy, Vendor::Dsh];

/// User MCP servers (matched by `serverName`) that Polyclave allows through
/// its MCP filter: every `dsh` role (Worker, Reviewer, Hub, manager, one-shot,
/// council) and ACP `review_only` Runs (user decision, 2026-12-18; a host
/// setting can replace this constant later). Every other user MCP server (for
/// example `runpod`, `github`) stays disabled or refused, and bundled plugin
/// MCP servers (such as `mcode-browser`) remain refused.
pub const ALLOWED_USER_MCP_SERVERS: &[&str] = &["hindsight"];

pub(crate) fn is_allowed_user_mcp_server(server_name: &str) -> bool {
    ALLOWED_USER_MCP_SERVERS.contains(&server_name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpInjection {
    CodexCliConfig,
    ClaudeMcpConfigFile,
    AcpBridge,
    DshPatchOverlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VendorCapabilities {
    pub vendor: Vendor,
    pub cli_name: &'static str,
    pub hub_provider_kind: &'static str,
    pub uses_host_staging: bool,
    pub mcp_injection: McpInjection,
    pub supports_reasoning_effort: bool,
    pub requires_external_isolation: bool,
}

pub const fn vendor_capabilities(vendor: Vendor) -> VendorCapabilities {
    match vendor {
        Vendor::Codex => VendorCapabilities {
            vendor,
            cli_name: "codex",
            hub_provider_kind: "codex_cli",
            uses_host_staging: true,
            mcp_injection: McpInjection::CodexCliConfig,
            supports_reasoning_effort: true,
            requires_external_isolation: false,
        },
        Vendor::Claude => VendorCapabilities {
            vendor,
            cli_name: "claude",
            hub_provider_kind: "claude_cli",
            uses_host_staging: true,
            mcp_injection: McpInjection::ClaudeMcpConfigFile,
            supports_reasoning_effort: true,
            requires_external_isolation: true,
        },
        Vendor::Agy => VendorCapabilities {
            vendor,
            cli_name: "agy",
            hub_provider_kind: "agy_cli",
            uses_host_staging: true,
            mcp_injection: McpInjection::AcpBridge,
            supports_reasoning_effort: false,
            requires_external_isolation: true,
        },
        Vendor::Dsh => VendorCapabilities {
            vendor,
            cli_name: "dsh",
            hub_provider_kind: "dsh_cli",
            uses_host_staging: true,
            mcp_injection: McpInjection::DshPatchOverlay,
            supports_reasoning_effort: true,
            requires_external_isolation: true,
        },
        Vendor::Mcode => VendorCapabilities {
            vendor,
            cli_name: "mcode",
            hub_provider_kind: "mcode_cli",
            uses_host_staging: true,
            mcp_injection: McpInjection::AcpBridge,
            supports_reasoning_effort: true,
            requires_external_isolation: true,
        },
    }
}

const fn isolation_vendor_label(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Codex => "Codex",
        Vendor::Claude => "Claude",
        Vendor::Agy => "agy",
        Vendor::Dsh => "dsh",
        Vendor::Mcode => "mcode",
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{} credential source is ambiguous or unavailable; check its configured directory", isolation_vendor_label(*.0))]
    VendorSource(Vendor),
    #[error("invalid worker configuration")]
    Invalid,
    #[error("Attempt build directory unavailable: it was removed before the launch")]
    BuildDirectoryMissing,
    #[error("{} worker not started: no verified external filesystem and network sandbox is available", isolation_vendor_label(*.0))]
    IsolationUnavailable(Vendor),
    #[error("private home changed or has unsafe permissions; verify its owner and restore the original directory")]
    PrivateHome,
    #[error("Claude session recovery incomplete: verify the previous Attempt and its private transcript")]
    ResumeIncomplete,
    #[error("isolated login changed or is unverified; preserve it and relink the account before automatic use")]
    LoginNeedsRelink,
    #[error("configured login source unavailable; retry when its directory is readable")]
    LoginUnavailable,
    #[error("dsh model '{model}' does not support reasoning effort '{requested}'; DeepSeek natively supports off, low, high, max and Polyclave accepts requesting low, high, max")]
    UnsupportedReasoningEffort { model: String, requested: String },
    #[error("dsh headless profile could not be read while preserving its agent-default-model configuration")]
    DshProfileUnreadable,
    #[error("dsh headless profile could not be parsed for MCP isolation; fix or simplify profiles/headless/cordis.patch.yml")]
    DshProfileUnparsable,
    #[error("dsh could not safely preserve the user's agent-default-model configuration; use literal provider/model/reasoningEffort values or pass both model and reasoning_effort explicitly")]
    DshModelConfigUnresolved,
    #[error("worker setup failed")]
    Io(#[from] std::io::Error),
}

/// Added backend implementations must return the actually confined launch command,
/// not merely assert that some sandbox is available.
pub trait WorkerIsolation: Send + Sync {
    fn verified_command(
        &self,
        worker: &Path,
        args: &[OsString],
        roots: &[PathBuf],
    ) -> Result<(PathBuf, Vec<OsString>), Error>;

    fn verified_worker_command(
        &self,
        worker: &Path,
        args: &[OsString],
        roots: &[PathBuf],
        config: &Path,
        mcp_url: &str,
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        self.verified_worker_command_for(Vendor::Claude, worker, args, roots, Some(config), mcp_url)
    }

    fn verified_worker_command_for(
        &self,
        _vendor: Vendor,
        worker: &Path,
        args: &[OsString],
        roots: &[PathBuf],
        _config: Option<&Path>,
        _mcp_url: &str,
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        self.verified_command(worker, args, roots)
    }

    fn verified_reviewer_command_for(
        &self,
        vendor: Vendor,
        worker: &Path,
        args: &[OsString],
        roots: &[PathBuf],
        config: Option<&Path>,
        mcp_url: &str,
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        self.verified_worker_command_for(vendor, worker, args, roots, config, mcp_url)
    }
}

pub struct WorkerCommand {
    pub executable: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub cwd: PathBuf,
}

pub struct WorkerContext<'a> {
    pub executable: &'a Path,
    pub state_dir: &'a Path,
    pub worktree: &'a Path,
    pub staging: &'a Path,
    pub primary_repo: &'a Path,
    pub final_mirror: &'a Path,
    pub mcp_url: &'a str,
    pub turn_id: i64,
    pub token: &'a str,
    pub model: Option<&'a str>,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub codex_service_tier: Option<String>,
    pub thread: Option<&'a str>,
}

fn effort_level(effort: ReasoningEffort) -> &'static str {
    match effort {
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
        ReasoningEffort::Xhigh => "xhigh",
        ReasoningEffort::Max => "max",
    }
}

pub fn tmp_config_path(state_dir: &Path, turn_id: i64) -> PathBuf {
    state_dir
        .join("tmp")
        .join(format!("mcp-turn-{turn_id}.json"))
}

pub fn tmp_dsh_patch_path(state_dir: &Path, turn_id: i64) -> PathBuf {
    state_dir
        .join("tmp")
        .join(format!("dsh-patch-turn-{turn_id}.yml"))
}

pub fn tmp_worker_scratch_dir(state_dir: &Path, turn_id: i64) -> PathBuf {
    state_dir.join("tmp").join(format!("worker-{turn_id}"))
}

pub(crate) fn prepare_worker_scratch_dir(state_dir: &Path, turn_id: i64) -> Result<PathBuf, Error> {
    private_dir(&state_dir.join("tmp"))?;
    let scratch = tmp_worker_scratch_dir(state_dir, turn_id);
    private_dir(&scratch)?;
    Ok(canonical_real_path(&scratch)?)
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn resolved_root(path: &Path, vendor: Vendor) -> Result<PathBuf, Error> {
    // Resolve again for each launch. A conventional directory may not
    // exist yet. Only synthesize missing suffixes below a verified parent;
    // a dangling link, an unreadable target or a relative root is ambiguous.
    if !path.is_absolute()
        || path
            .components()
            .any(|p| p == std::path::Component::ParentDir)
    {
        return Err(Error::VendorSource(vendor));
    }
    for ancestor in path.ancestors() {
        match ancestor.symlink_metadata() {
            Ok(_) => {
                let real =
                    canonical_real_path(ancestor).map_err(|_| Error::VendorSource(vendor))?;
                if !real.is_dir() {
                    return Err(Error::VendorSource(vendor));
                }
                let suffix = path.strip_prefix(ancestor).map_err(|_| Error::Invalid)?;
                let result = if suffix.as_os_str().is_empty() {
                    real
                } else {
                    real.join(suffix)
                };
                if result.parent().is_none() {
                    return Err(Error::VendorSource(vendor));
                }
                return Ok(result);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(Error::VendorSource(vendor)),
        }
    }
    Err(Error::VendorSource(vendor))
}

/// The first entry is used for provisioning. Sandbox policy must also
/// protect *inactive* overrides and the conventional path.
fn vendor_sources(
    vendor: Vendor,
    home: Option<&Path>,
    getenv: impl Fn(&str) -> Option<OsString>,
) -> Vec<PathBuf> {
    let (keys, default): (&[&str], _) = match vendor {
        Vendor::Codex => (&["CODEX_HOME"], ".codex"),
        Vendor::Claude => (&["CLAUDE_CONFIG_DIR"], ".claude"),
        Vendor::Agy => (&["AGY_HOME", "GEMINI_HOME"], ".gemini"),
        Vendor::Dsh => (&["DSH_HOME"], ".dsh"),
        Vendor::Mcode => return Vec::new(), // own native isolated login
    };
    keys.iter()
        .filter_map(|key| getenv(key))
        .filter(|path| vendor != Vendor::Dsh || !path.is_empty())
        .map(PathBuf::from)
        .chain(home.map(|dir| dir.join(default)))
        .collect()
}

pub(crate) fn default_vendor_source(vendor: Vendor) -> Option<PathBuf> {
    vendor_sources(vendor, user_home_dir().as_deref(), |key| {
        std::env::var_os(key)
    })
    .into_iter()
    .next()
}

/// Returns the user's `dsh` home directory (`DSH_HOME` if set and non-empty, else `~/.dsh`).
pub fn dsh_user_home() -> Option<PathBuf> {
    default_vendor_source(Vendor::Dsh)
}

/// Returns the `CLAUDE_SECURESTORAGE_CONFIG_DIR` value matching the user's active
/// Claude login so an isolated `CLAUDE_CONFIG_DIR` still reads existing credentials.
pub fn claude_secure_storage_dir() -> OsString {
    std::env::var_os("CLAUDE_CONFIG_DIR").unwrap_or_default()
}

/// Creates a private directory, tolerating one that already exists as a real directory.
pub(crate) fn private_dir(path: &Path) -> Result<(), Error> {
    match create_private_dir(path) {
        Ok(()) => Ok(()),
        Err(e)
            if e.kind() == std::io::ErrorKind::AlreadyExists
                && std::fs::symlink_metadata(path)?.file_type().is_dir() =>
        {
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

/// Ensures `<staging>/polyclave-tmp` exists (`0700`) and returns its path.
pub(crate) fn prepare_staging_tmp_dir(staging: &Path) -> Result<PathBuf, Error> {
    let dir = staging.join("polyclave-tmp");
    private_dir(&dir)?;
    Ok(dir)
}

/// Prepares `<state_dir>/isolated-homes/<vendor>` for a Worker and links only credentials and `skills`.
pub fn prepare_isolated_home(state_dir: &Path, vendor: Vendor) -> Result<PathBuf, Error> {
    prepare_isolated_home_from(state_dir, vendor, default_vendor_source(vendor).as_deref())
}

// Concurrent turns share only the host-side refresh of login/skill links.
// Serialize that operation per destination, never CLI execution or Hub migration.
fn refresh_gate(path: PathBuf) -> Result<std::sync::Arc<std::sync::Mutex<()>>, Error> {
    use std::{
        collections::HashMap,
        sync::{Arc, LazyLock, Mutex, Weak},
    };
    static GATES: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut gates = GATES.lock().map_err(|_| Error::Invalid)?;
    gates.retain(|_, weak| weak.strong_count() != 0);
    if let Some(gate) = gates.get(&path).and_then(Weak::upgrade) {
        return Ok(gate);
    }
    let gate = Arc::new(Mutex::new(()));
    gates.insert(path, Arc::downgrade(&gate));
    Ok(gate)
}

/// Variant of `prepare_isolated_home` with an explicit source directory for deterministic tests.
pub fn prepare_isolated_home_from(
    state_dir: &Path,
    vendor: Vendor,
    source_dir: Option<&Path>,
) -> Result<PathBuf, Error> {
    let target = canonical_real_path(state_dir)?
        .join("isolated-homes")
        .join(vendor_capabilities(vendor).cli_name);
    let gate = refresh_gate(target)?;
    let _guard = gate.lock().map_err(|_| Error::Invalid)?;
    let source = source_dir.map(|p| resolved_root(p, vendor)).transpose()?;
    prepare_home_under(state_dir, "isolated-homes", vendor, source.as_deref())
}

/// Prepares `<state_dir>/hub-homes/<vendor>` for the Hub and one-shot reviewer
/// (a directory a sandboxed Worker cannot read or write) and links only
/// credentials and `skills`.
pub fn prepare_hub_home(state_dir: &Path, vendor: Vendor) -> Result<PathBuf, Error> {
    prepare_hub_home_for_threads(state_dir, vendor, &[])
}

/// Variant of `prepare_hub_home` that restricts one-time session migration to
/// the Hub's own `agent_thread_id`s (from `hub_provider_threads`) and Hub cwd.
pub fn prepare_hub_home_for_threads(
    state_dir: &Path,
    vendor: Vendor,
    hub_thread_ids: &[String],
) -> Result<PathBuf, Error> {
    prepare_hub_home_from_for_threads(
        state_dir,
        vendor,
        default_vendor_source(vendor).as_deref(),
        hub_thread_ids,
    )
}

/// Variant of `prepare_hub_home` with an explicit source directory for deterministic tests.
pub fn prepare_hub_home_from(
    state_dir: &Path,
    vendor: Vendor,
    source_dir: Option<&Path>,
) -> Result<PathBuf, Error> {
    prepare_hub_home_from_for_threads(state_dir, vendor, source_dir, &[])
}

/// Variant of `prepare_hub_home_from` with explicit Hub `agent_thread_id`s for
/// deterministic tests.
pub fn prepare_hub_home_from_for_threads(
    state_dir: &Path,
    vendor: Vendor,
    source_dir: Option<&Path>,
    hub_thread_ids: &[String],
) -> Result<PathBuf, Error> {
    prepare_home_under_with_migration(
        state_dir,
        "hub-homes",
        vendor,
        source_dir,
        true,
        hub_thread_ids,
    )
}

/// Test-only entry point that provisions `hub-homes/<vendor>` without migrating
/// session state from `isolated-homes/<vendor>`.
#[doc(hidden)]
pub fn prepare_hub_home_without_migration_for_test(
    state_dir: &Path,
    vendor: Vendor,
    source_dir: Option<&Path>,
) -> Result<PathBuf, Error> {
    prepare_home_under_with_migration(state_dir, "hub-homes", vendor, source_dir, false, &[])
}

fn prepare_home_under(
    state_dir: &Path,
    bucket: &str,
    vendor: Vendor,
    source_dir: Option<&Path>,
) -> Result<PathBuf, Error> {
    prepare_home_under_with_migration(
        state_dir,
        bucket,
        vendor,
        source_dir,
        bucket == "hub-homes",
        &[],
    )
}

fn credential_entries(vendor: Vendor) -> &'static [&'static str] {
    match vendor {
        Vendor::Codex => &["auth.json"],
        Vendor::Claude => &[".credentials.json"],
        Vendor::Agy => &[
            "credentials.json",
            "oauth_creds.json",
            "antigravity-cli/antigravity-oauth-token",
            // The unified login (seen with agy 1.5.32) needs its marker and token.
            "antigravity-unified-session",
            "antigravity-cli/antigravity-oauth-token-unified",
        ],
        Vendor::Dsh => &[".credentials.yaml", "auth.json", "credentials.json"],
        Vendor::Mcode => &[],
    }
}

fn prepare_home_under_with_migration(
    state_dir: &Path,
    bucket: &str,
    vendor: Vendor,
    source_dir: Option<&Path>,
    migrate_hub_state: bool,
    hub_thread_ids: &[String],
) -> Result<PathBuf, Error> {
    let vendor_name = vendor_capabilities(vendor).cli_name;
    let entries = credential_entries(vendor);
    let parent = state_dir.join(bucket);
    let isolated = parent.join(vendor_name);
    let root = Dir::source(state_dir)?;
    let group = Dir::ensure(&parent)?;
    private_copy::bind(state_dir, bucket, &group)?;
    let home = Dir::ensure(&isolated).map_err(|_| Error::PrivateHome)?;
    private_copy::bind(state_dir, &format!("{bucket}-{vendor_name}"), &home)?;
    let isolated = canonical_real_path(&isolated)?;
    let dst_skills = isolated.join("skills");
    let skills = Dir::ensure(&dst_skills)?;
    private_copy::bind(
        state_dir,
        &format!("{bucket}-{vendor_name}-skills"),
        &skills,
    )?;
    root.verify()?;
    group.verify()?;
    home.verify()?;
    if source_dir == Some(isolated.as_path()) {
        // An explicitly selected native isolated login is not an import.
        return Ok(isolated);
    }
    managed_login::sync(
        state_dir,
        &isolated,
        &format!("{bucket}-{vendor_name}"),
        source_dir,
        entries,
    )?;
    if let Some(src_root) = source_dir {
        if vendor != Vendor::Mcode {
            sync_isolated_skills_dir(&src_root.join("skills"), &dst_skills)?;
        }
    }
    skills.verify()?;
    home.verify()?;
    if migrate_hub_state {
        migrate_hub_session_state(state_dir, vendor, &isolated, hub_thread_ids)?;
    }
    home.verify()?;
    Ok(isolated)
}

const HUB_MIGRATION_MARKER: &str = ".migrated-from-isolated";

// NotFound is the only successful absence. A malformed or inaccessible
// marker/source must not turn a retryable migration into a permanent no-op.
fn migration_dir(path: &Path) -> Result<bool, Error> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_dir() => Ok(true),
        Ok(_) => Err(Error::Invalid),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn migration_record(path: &Path) -> Result<bool, Error> {
    match std::fs::symlink_metadata(path) {
        Ok(meta)
            if meta.is_file()
                && meta.len() == 0
                && polyclave_os::is_owned_by_current_user(&meta) =>
        {
            Ok(true)
        }
        Ok(_) => Err(Error::Invalid),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

// Hold the same inode across launches: removing the lock on exit would split
// waiters across two locks. The OS releases it even if the migrator exits.
fn lock_hub_migration(dst_home: &Path) -> Result<std::fs::File, Error> {
    let path = dst_home.join(".migration.lock");
    migration_record(&path)?;
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    lock.lock()?;
    Ok(lock)
}

fn migrate_hub_session_state(
    state_dir: &Path,
    vendor: Vendor,
    dst_home: &Path,
    hub_thread_ids: &[String],
) -> Result<(), Error> {
    // The marker lives under `hub-homes/<vendor>/`, which is already out of a
    // sandboxed Worker's reach, so writing it does not make the Hub home
    // writable by a Worker.
    let marker = dst_home.join(HUB_MIGRATION_MARKER);
    let _lock = lock_hub_migration(dst_home)?;
    if migration_record(&marker)? {
        return Ok(());
    }
    let vendor_name = vendor_capabilities(vendor).cli_name;
    let bucket = state_dir.join("isolated-homes");
    let src_home = bucket.join(vendor_name);
    let ids: Vec<&str> = hub_thread_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let copied_bytes = if migration_dir(&bucket)? && migration_dir(&src_home)? {
        match vendor {
            Vendor::Claude => migrate_claude_hub_projects(state_dir, &src_home, dst_home)?,
            Vendor::Dsh => migrate_dsh_hub_state(state_dir, &src_home, dst_home, &ids)?,
            Vendor::Codex => migrate_thread_subdirs(
                &src_home,
                dst_home,
                &["sessions", "archived_sessions"],
                &ids,
            )?,
            Vendor::Agy => migrate_thread_subdirs(&src_home, dst_home, &["antigravity-cli"], &ids)?,
            Vendor::Mcode => 0,
        }
    } else {
        0
    };
    // Publish the legacy empty marker only after all copies and the marker
    // sync succeed. Link rather than replace an unexpected competing entry.
    let pending = dst_home.join(format!(".migration-{}.tmp", uuid::Uuid::new_v4()));
    write_private_file(&pending, b"")?;
    let published = std::fs::hard_link(&pending, &marker);
    let _ = std::fs::remove_file(pending);
    published?;
    if copied_bytes > 0 {
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "migrated {vendor_name} hub session state: {copied_bytes} bytes"
        );
    }
    Ok(())
}

fn hub_cwd_candidates(state_dir: &Path) -> Vec<PathBuf> {
    let raw = state_dir.join("hub-read-only");
    let mut out = vec![raw.clone()];
    let canon = canonical_real_path(&raw).ok().or_else(|| {
        canonical_real_path(state_dir)
            .ok()
            .map(|s| s.join("hub-read-only"))
    });
    if let Some(canon) = canon {
        if !out.contains(&canon) {
            out.push(canon);
        }
    }
    out
}

fn claude_hub_key(cwd: &str) -> String {
    cwd.replace(|c: char| !c.is_ascii_alphanumeric(), "-")
}

// Some keys can have two dashes for an astral character, one per UTF-16
// code unit. Preserve this spelling only when observed in the source.
fn claude_hub_utf16_key(cwd: &str) -> String {
    cwd.encode_utf16()
        .map(|unit| {
            char::from_u32(u32::from(unit))
                .filter(char::is_ascii_alphanumeric)
                .unwrap_or('-')
        })
        .collect()
}

fn claude_hub_spellings(cwd: &str) -> Vec<String> {
    // Only a Windows drive/UNC prefix can account for extra leading dashes.
    // Folding arbitrary names or stripping every dash also matches other projects.
    let mut names = vec![cwd.to_owned()];
    if let [drive @ (b'a'..=b'z' | b'A'..=b'Z'), b':', b'\\' | b'/', ..] = cwd.as_bytes() {
        for letter in [drive.to_ascii_lowercase(), drive.to_ascii_uppercase()] {
            let path = format!("{}{}", char::from(letter), &cwd[1..]);
            names.push(format!(r"\\?\{path}"));
            if path != cwd {
                names.push(path);
            }
        }
    } else if let Some(unc) = cwd.strip_prefix(r"\\") {
        names.push(format!(r"\\?\UNC\{unc}"));
    }
    names
}

#[test]
fn claude_windows_keys_treat_drive_case_and_verbatim_prefix_as_aliases() {
    let variants = claude_hub_spellings(r"Q:\Application Support\P.1\hub-read-only");
    let keys: Vec<_> = variants.iter().map(|cwd| claude_hub_key(cwd)).collect();
    assert_eq!(keys.len(), 4);
    for prefix in ["Q", "q", "----Q", "----q"] {
        assert!(keys.contains(&format!("{prefix}--Application-Support-P-1-hub-read-only")));
    }
}

fn check_claude_hub_history(project: &Path, cwds: &[String]) -> Result<(), Error> {
    // Two different paths can encode to a single directory. Older records
    // omit cwd; any *contradictory* record vetoes the entire copy. Read only
    // the top-level location, never resolve paths supplied by a transcript.
    #[derive(serde::Deserialize)]
    struct Location {
        cwd: Option<String>,
    }
    for entry in std::fs::read_dir(project)? {
        let entry = entry?;
        if entry.path().extension() != Some(OsStr::new("jsonl")) {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(Error::Invalid);
        }
        let file = std::io::BufReader::new(std::fs::File::open(entry.path())?);
        for record in serde_json::Deserializer::from_reader(file).into_iter::<Location>() {
            let location = record.map_err(|_| Error::Invalid)?;
            if location.cwd.is_some_and(|cwd| !cwds.contains(&cwd)) {
                return Err(Error::Invalid);
            }
        }
    }
    Ok(())
}

fn migrate_claude_hub_projects(
    state_dir: &Path,
    src_home: &Path,
    dst_home: &Path,
) -> Result<u64, Error> {
    let src_projects = src_home.join("projects");
    if !migration_dir(&src_projects)? {
        return Ok(0);
    }
    let candidates = hub_cwd_candidates(state_dir);
    let mut cwds = Vec::new();
    for path in &candidates {
        let cwd = normalize_link_target(path);
        cwds.extend(claude_hub_spellings(cwd.to_str().ok_or(Error::Invalid)?));
    }
    let mut keys = Vec::new();
    for cwd in &cwds {
        keys.push((claude_hub_key(cwd), false));
        keys.push((claude_hub_utf16_key(cwd), true));
        keys.push((cwd.replace(['/', '\\', '.'], "-"), false));
    }

    // Finish selection before writing anything. A second candidate is not
    // evidence that the two histories belong to the same project.
    let mut source = None;
    for entry in std::fs::read_dir(&src_projects)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some((_, utf16)) = keys.iter().find(|(key, _)| name == OsStr::new(key)) {
            if !entry.file_type()?.is_dir() || source.is_some() {
                return Err(Error::Invalid);
            }
            source = Some((entry.path(), *utf16));
        }
    }
    let Some((source, utf16)) = source else {
        return Ok(0);
    };
    check_claude_hub_history(&source, &cwds)?;
    let canonical = normalize_link_target(candidates.last().ok_or(Error::Invalid)?);
    let cwd = canonical.to_str().ok_or(Error::Invalid)?;
    let key = if utf16 {
        claude_hub_utf16_key(cwd)
    } else {
        claude_hub_key(cwd)
    };
    let dst_projects = dst_home.join("projects");
    private_dir(&dst_projects)?;
    copy_dir_missing(&source, &dst_projects.join(key))
}

fn migrate_dsh_hub_state(
    state_dir: &Path,
    src_home: &Path,
    dst_home: &Path,
    thread_ids: &[&str],
) -> Result<u64, Error> {
    let mut copied = 0u64;
    let src_sessions = src_home.join("sessions");
    if migration_dir(&src_sessions)? {
        let source = Dir::source(&src_sessions)?;
        let hub_cwds = hub_cwd_candidates(state_dir);
        let dst_sessions = dst_home.join("sessions");
        for entry in std::fs::read_dir(&src_sessions)? {
            let entry = entry?;
            source.verify()?;
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let src_path = entry.path();
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            let dst_path = dst_sessions.join(&file_name);
            if file_type.is_dir() {
                if matches_any_thread_id(&name, thread_ids) {
                    Dir::ensure(&dst_sessions)?;
                    copied += copy_dir_missing(&src_path, &dst_path)?;
                }
            } else if file_type.is_file()
                && dsh_session_belongs_to_hub(&src_path, &name, &hub_cwds, thread_ids)
            {
                Dir::ensure(&dst_sessions)?;
                copied += copy_file_missing(&src_path, &dst_path)?;
            }
        }
    }
    for dir_name in ["llm-deepseek", "attachments"] {
        let src_dir = src_home.join(dir_name);
        if migration_dir(&src_dir)? {
            copied += copy_dir_missing(&src_dir, &dst_home.join(dir_name))?;
        }
    }
    Ok(copied)
}

fn dsh_session_belongs_to_hub(
    path: &Path,
    file_name: &str,
    hub_cwds: &[PathBuf],
    thread_ids: &[&str],
) -> bool {
    if matches_any_thread_id(file_name, thread_ids) {
        return true;
    }
    if let Ok(file) = private_copy::open_source(path) {
        if let Ok(val) =
            serde_json::from_reader::<_, serde_json::Value>(std::io::BufReader::new(file))
        {
            for key in ["cwd", "workingDirectory", "repo_cwd", "workspace"] {
                if let Some(raw_cwd) = val.get(key).and_then(|v| v.as_str()) {
                    let p = PathBuf::from(raw_cwd);
                    let canon = canonical_real_path(&p).ok();
                    return hub_cwds
                        .iter()
                        .any(|h| h == &p || canon.as_ref().is_some_and(|c| c == h));
                }
            }
        }
    }
    thread_ids.is_empty()
}

fn migrate_thread_subdirs(
    src_home: &Path,
    dst_home: &Path,
    subdirs: &[&str],
    thread_ids: &[&str],
) -> Result<u64, Error> {
    if thread_ids.is_empty() {
        return Ok(0);
    }
    let mut copied = 0u64;
    for dir_name in subdirs {
        let src_dir = src_home.join(dir_name);
        if !migration_dir(&src_dir)? {
            continue;
        }
        copied += copy_matching_thread_entries(&src_dir, &dst_home.join(dir_name), thread_ids)?;
    }
    Ok(copied)
}

fn copy_matching_thread_entries(src: &Path, dst: &Path, thread_ids: &[&str]) -> Result<u64, Error> {
    let source = Dir::source(src)?;
    let mut copied = 0u64;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        source.verify()?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            if matches_any_thread_id(&entry.file_name().to_string_lossy(), thread_ids) {
                return Err(Error::PrivateHome);
            }
            continue;
        }
        let src_path = entry.path();
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        let dst_path = dst.join(&file_name);
        if file_type.is_dir() {
            if matches_any_thread_id(&name, thread_ids) {
                ensure_private_dir_tree(dst)?;
                copied += copy_dir_missing(&src_path, &dst_path)?;
            } else {
                copied += copy_matching_thread_entries(&src_path, &dst_path, thread_ids)?;
            }
        } else if file_type.is_file() && matches_any_thread_id(&name, thread_ids) {
            ensure_private_dir_tree(dst)?;
            copied += copy_file_missing(&src_path, &dst_path)?;
        }
    }
    Ok(copied)
}

fn matches_any_thread_id(name: &str, thread_ids: &[&str]) -> bool {
    thread_ids.iter().any(|id| matches_thread_id(name, id))
}

fn matches_thread_id(name: &str, thread_id: &str) -> bool {
    if thread_id.is_empty() {
        return false;
    }
    for (idx, _) in name.match_indices(thread_id) {
        let before_ok = name[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        let after_ok = name[idx + thread_id.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn ensure_private_dir_tree(path: &Path) -> Result<(), Error> {
    match Dir::private(path) {
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    ensure_private_dir_tree(path.parent().ok_or(Error::Invalid)?)?;
    Dir::ensure(path)?;
    Ok(())
}

fn copy_file_missing(src: &Path, dst: &Path) -> Result<u64, Error> {
    private_copy::copy_missing(src, dst)
}

fn copy_dir_missing(src: &Path, dst: &Path) -> Result<u64, Error> {
    let source = Dir::source(src)?;
    let target = Dir::ensure(dst)?;
    let mut copied = 0u64;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        source.verify()?;
        target.verify()?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copied += copy_dir_missing(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            copied += copy_file_missing(&src_path, &dst_path)?;
        } else {
            return Err(Error::PrivateHome);
        }
    }
    source.verify()?;
    target.verify()?;
    Ok(copied)
}

fn normalize_link_target(target: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(raw) = target.to_str() {
            if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{unc}"));
            }
            if let Some(stripped) = raw.strip_prefix(r"\\?\") {
                return PathBuf::from(stripped);
            }
        }
    }
    target.to_path_buf()
}

fn sync_isolated_skills_dir(src_skills: &Path, dst_skills: &Path) -> Result<(), Error> {
    let src_real = if src_skills.is_dir() {
        Some(canonical_real_path(src_skills)?)
    } else {
        None
    };
    if let Ok(entries) = std::fs::read_dir(dst_skills) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                let points_into_src = src_real.as_ref().is_some_and(|root| {
                    std::fs::read_link(&path)
                        .is_ok_and(|target| normalize_link_target(&target).starts_with(root))
                });
                let still_exists = src_real
                    .as_ref()
                    .is_some_and(|root| root.join(entry.file_name()).exists());
                if src_real.is_none() || (points_into_src && !still_exists) {
                    let _ = remove_isolated_entry(&path, &meta);
                }
            }
        }
    }
    let Some(src_real) = src_real else {
        return Ok(());
    };
    for entry in std::fs::read_dir(&src_real)? {
        let entry = entry?;
        let dst_entry = dst_skills.join(entry.file_name());
        if let Ok(meta) = std::fs::symlink_metadata(&dst_entry) {
            if !meta.file_type().is_symlink() {
                // Keep real host-managed skills (e.g. Teach-Once) untouched.
                continue;
            }
        }
        sync_isolated_entry(&entry.path(), &dst_entry)?;
    }
    Ok(())
}

fn sync_isolated_entry(src: &Path, dst: &Path) -> Result<(), Error> {
    let existing = std::fs::symlink_metadata(dst).ok();
    if src.exists() {
        let target = canonical_real_path(src)?;
        if let Some(meta) = existing {
            if meta.file_type().is_symlink() && std::fs::read_link(dst).is_ok_and(|l| l == target) {
                return Ok(());
            }
            remove_isolated_entry(dst, &meta)?;
        }
        prepare_isolated_link(&target, dst)?;
    } else if let Some(meta) = existing {
        if meta.file_type().is_symlink() {
            remove_isolated_entry(dst, &meta)?;
        }
    }
    Ok(())
}

fn remove_isolated_entry(path: &Path, meta: &std::fs::Metadata) -> Result<(), Error> {
    if meta.file_type().is_symlink() {
        #[cfg(windows)]
        if std::fs::remove_file(path).is_err() {
            std::fs::remove_dir(path)?;
        }
        #[cfg(not(windows))]
        std::fs::remove_file(path)?;
    } else if meta.file_type().is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn roots(ctx: &WorkerContext<'_>) -> Result<[PathBuf; 2], Error> {
    let roots = [
        canonical_real_path(ctx.worktree)?,
        canonical_real_path(ctx.staging)?,
    ];
    let protected = [
        canonical_real_path(ctx.primary_repo)?,
        canonical_real_path(ctx.final_mirror)?,
    ];
    if roots.iter().any(|w| {
        protected
            .iter()
            .any(|p| w.starts_with(p) || p.starts_with(w))
    }) || roots[0].starts_with(&roots[1])
        || roots[1].starts_with(&roots[0])
    {
        return Err(Error::Invalid);
    }
    Ok(roots)
}

/// Returns a fresh turn-scope marker UUID for `POLYCLAVE_TURN_SCOPE`.
pub fn new_turn_scope() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Returns the minimal environment allowlist shared by Worker and Hub CLI subprocesses.
///
/// Worker subprocesses additionally receive `POLYCLAVE_DEV_PORTS=<start>-<end>`
/// and `PORT=<start>` (via [`apply_dev_ports_env`] or the ACP bridge) so any dev
/// server or browser test started by a Worker listens inside its reserved
/// loopback window — the only outbound loopback ports Seatbelt permits besides
/// the host MCP port.
pub fn base_environment() -> Vec<(OsString, OsString)> {
    const KEYS: &[&str] = &[
        "HOME",
        "USER",
        "LOGNAME",
        "USERPROFILE",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "TERM",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ];
    let mut env: Vec<(OsString, OsString)> = KEYS
        .iter()
        .filter_map(|k| std::env::var_os(k).map(|v| (OsString::from(k), v)))
        .collect();
    env.push((OsString::from("PATH"), polyclave_os::augmented_path_env()));
    env.push((OsString::from("GIT_TERMINAL_PROMPT"), OsString::from("0")));
    env
}

/// Keychain service and account holding a long-lived Claude OAuth token
/// (`claude setup-token`). The Seatbelt profile denies keychain reads, so the
/// sandboxed Claude CLI cannot reach its own login; the host reads this one
/// explicitly bound credential instead and passes it in the environment.
pub const CLAUDE_CREDENTIAL_SERVICE: &str = "Polyclave.Claude";
pub const CLAUDE_CREDENTIAL_ACCOUNT: &str = "oauth_token";

static CLAUDE_KEYCHAIN_DISABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Disables macOS/Windows Keychain lookup in [`claude_auth_environment`] (for
/// offline tests that must not touch the developer's real keychain).
pub fn set_claude_keychain_disabled(disabled: bool) {
    CLAUDE_KEYCHAIN_DISABLED.store(disabled, std::sync::atomic::Ordering::Release);
}

/// Returns non-empty Claude API/OAuth credentials for controlled passthrough to
/// Claude Worker and Hub CLI subprocesses: the host environment first, then the
/// explicitly bound `Polyclave.Claude` keychain token.
pub fn claude_auth_environment() -> Vec<(OsString, OsString)> {
    let env: Vec<(OsString, OsString)> = ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"]
        .into_iter()
        .filter_map(|k| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(|v| (OsString::from(k), v))
        })
        .collect();
    if !env.is_empty() {
        return env;
    }
    if CLAUDE_KEYCHAIN_DISABLED.load(std::sync::atomic::Ordering::Acquire)
        || std::env::var_os("POLYCLAVE_NO_KEYCHAIN").is_some_and(|v| !v.is_empty() && v != "0")
    {
        return Vec::new();
    }
    polyclave_os::read_provider_credential_cached(
        CLAUDE_CREDENTIAL_SERVICE,
        CLAUDE_CREDENTIAL_ACCOUNT,
    )
    .ok()
    .map(|token| token.trim().to_owned())
    .filter(|token| !token.is_empty())
    .map(|token| {
        vec![(
            OsString::from("CLAUDE_CODE_OAUTH_TOKEN"),
            OsString::from(token),
        )]
    })
    .unwrap_or_default()
}

fn push_option(args: &mut Vec<OsString>, flag: &str, value: impl AsRef<OsStr>) {
    args.push(flag.into());
    args.push(value.as_ref().to_owned());
}

/// Keep the CLI and its shell tool in the same fresh staging subdirectory.
pub(crate) fn apply_staging_temp_env(
    staging: &Path,
    call_id: uuid::Uuid,
    env: &mut Vec<(OsString, OsString)>,
    extra_keys: &[&str],
) -> Result<(), Error> {
    let dir = prepare_staging_tmp_dir(staging)?.join(call_id.to_string());
    create_private_dir(&dir)?;
    apply_temp_dir_env(&dir, env, extra_keys)
}

/// Ensures `temp` exists (`0700`) and sets `TMPDIR`, `TMP`, `TEMP` (plus any
/// extra vendor temp vars) in `env` to `temp`.
pub(crate) fn apply_temp_dir_env(
    temp: &Path,
    env: &mut Vec<(OsString, OsString)>,
    extra_keys: &[&str],
) -> Result<(), Error> {
    private_dir(temp)?;
    env.retain(|(key, _)| {
        key != "TMPDIR"
            && key != "TMP"
            && key != "TEMP"
            && !extra_keys.iter().any(|extra| key == *extra)
    });
    for key in ["TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .chain(extra_keys.iter().copied())
    {
        env.push((key.into(), temp.as_os_str().to_owned()));
    }
    Ok(())
}

/// Ensures `<scratch>/cargo-target` exists (`0700`) and sets `CARGO_TARGET_DIR`
/// in `env` to it so a `review_only` Run never writes into the worktree's
/// `target/` directory and the runner's turn cleanup removes it with `scratch`.
pub(crate) fn apply_reviewer_build_env(
    scratch: &Path,
    env: &mut Vec<(OsString, OsString)>,
) -> Result<(), Error> {
    let target = scratch.join("cargo-target");
    private_dir(&target)?;
    env.retain(|(key, _)| key != "CARGO_TARGET_DIR");
    env.push(("CARGO_TARGET_DIR".into(), target.into_os_string()));
    Ok(())
}

/// The one build directory a Worker Attempt may write, keyed by its worktree
/// name (`<run>-a<N>`). The host registers the parent directory and creates
/// this child. `CARGO_TARGET_DIR` points one level below it.
pub fn attempt_build_target(state_dir: &Path, worktree: &Path) -> Option<PathBuf> {
    let attempt = worktree.file_name()?;
    Some(state_dir.join("attempt-build").join(attempt).join("target"))
}

/// The Worker's build directory, if the host prepared one before this launch.
pub(crate) fn prepared_build_target(state_dir: &Path, worktree: &Path) -> Option<PathBuf> {
    attempt_build_target(state_dir, worktree)
        .filter(|path| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()))
}

pub(crate) fn apply_worker_build_env(target: Option<&Path>, env: &mut Vec<(OsString, OsString)>) {
    if let Some(target) = target {
        env.retain(|(key, _)| key != "CARGO_TARGET_DIR");
        // Cargo creates its target through a temporary sibling that it renames,
        // also after `cargo clean`, so the sibling must be writable too.
        env.push(("CARGO_TARGET_DIR".into(), target.join("cargo").into()));
    }
}

const DEV_PORT_BASE: u16 = 42000;
const DEV_PORT_WINDOW: u16 = 20;
const DEV_PORT_SLOTS: u64 = 300;

/// Extracts the Run id from a worktree path (`.../worktrees/<run_id>-a<N>`),
/// falling back to the directory name (or full path) for custom test paths.
fn run_id_from_worktree(worktree: &Path) -> &str {
    let Some(name) = worktree.file_name().and_then(|n| n.to_str()) else {
        return worktree.to_str().unwrap_or("");
    };
    if let Some((prefix, attempt)) = name.rsplit_once("-a") {
        if !prefix.is_empty() && !attempt.is_empty() && attempt.bytes().all(|b| b.is_ascii_digit())
        {
            return prefix;
        }
    }
    name
}

/// Returns the reserved 20-port loopback dev range `(start, end)` (inclusive)
/// for a Run's worktree.
///
/// Arithmetic:
/// - Base port: `42000`, window size: `20` ports (`start..=start + 19`).
/// - Slots: `300`, covering `42000..=47999` (below the `49152..=65535` ephemeral
///   range).
/// - The Run id extracted from `worktree` is hashed with FNV-1a 64-bit;
///   `slot = hash % 300`, `start = 42000 + slot * 20`, `end = start + 19`.
///   Two parallel Runs rarely share a slot, while all turns/attempts of the
///   same Run share the same window.
pub fn dev_port_range_for_worktree(worktree: &Path) -> (u16, u16) {
    let run_id = run_id_from_worktree(worktree);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in run_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let slot = (hash % DEV_PORT_SLOTS) as u16;
    let start = DEV_PORT_BASE + slot * DEV_PORT_WINDOW;
    (start, start + DEV_PORT_WINDOW - 1)
}

/// Sets `POLYCLAVE_DEV_PORTS=<start>-<end>` and `PORT=<start>` in `env` so a
/// Worker's dev servers and browser tests listen inside its Seatbelt-allowed
/// loopback range.
pub(crate) fn apply_dev_ports_env(worktree: &Path, env: &mut Vec<(OsString, OsString)>) {
    let (start, end) = dev_port_range_for_worktree(worktree);
    env.retain(|(key, _)| key != "POLYCLAVE_DEV_PORTS" && key != "PORT");
    env.push((
        OsString::from("POLYCLAVE_DEV_PORTS"),
        OsString::from(format!("{start}-{end}")),
    ));
    env.push((OsString::from("PORT"), OsString::from(start.to_string())));
}
