use crate::{
    apply_staging_temp_env, base_environment, claude_secure_storage_dir, prepare_isolated_home,
    push_option, roots, tmp_config_path, Error, WorkerCommand, WorkerContext, WorkerIsolation,
};
use polyclave_os::{
    canonical_real_path, create_private_dir, resolve_cli_binary, write_private_file,
};
use polyclave_proto::{AgentEvent, ReasoningEffort, Vendor};
use serde_json::{json, Value};
use std::{ffi::OsString, path::Path, sync::Arc};
#[cfg(target_os = "macos")]
use std::{os::unix::fs::MetadataExt, path::PathBuf};
use uuid::Uuid;

#[cfg(target_os = "macos")]
struct VendorSensitivePaths {
    vendor: Vendor,
    home_subpaths: &'static [&'static str],
    home_literals: &'static [&'static str],
}

#[cfg(target_os = "macos")]
const VENDOR_CREDENTIAL_PATHS: &[VendorSensitivePaths] = &[
    VendorSensitivePaths {
        vendor: Vendor::Codex,
        home_subpaths: &[".codex"],
        home_literals: &[],
    },
    VendorSensitivePaths {
        vendor: Vendor::Claude,
        home_subpaths: &[".claude"],
        home_literals: &[".claude.json"],
    },
    VendorSensitivePaths {
        vendor: Vendor::Agy,
        // agy keeps its login in ~/.gemini and the user's login keychain.
        home_subpaths: &[".gemini", "Library/Keychains"],
        home_literals: &[],
    },
    VendorSensitivePaths {
        vendor: Vendor::Dsh,
        home_subpaths: &[".dsh"],
        home_literals: &[],
    },
];

#[cfg(target_os = "macos")]
const ALWAYS_DENIED_HOME_SUBPATHS: &[&str] = &[
    ".ssh",
    ".config/gh",
    ".aws",
    ".gnupg",
    ".kube",
    ".config/gcloud",
    ".zsh_sessions",
    "Library/Safari",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/BraveSoftware/Brave-Browser",
    "Library/Application Support/Arc",
    "Library/Application Support/Firefox",
    "Library/Cookies",
    "Library/Mail",
    "Library/Messages",
];

#[cfg(target_os = "macos")]
const ALWAYS_DENIED_HOME_LITERALS: &[&str] = &[
    ".netrc",
    ".git-credentials",
    ".zsh_history",
    ".bash_history",
];

#[cfg(target_os = "macos")]
pub struct MacosSeatbeltIsolation {
    sandbox_exec: PathBuf,
    state_dir: PathBuf,
    home_dir: Option<PathBuf>,
    dsh_home: Option<PathBuf>,
    proxy_urls: Vec<String>,
}

#[cfg(target_os = "macos")]
impl MacosSeatbeltIsolation {
    pub fn detect(state_dir: &Path) -> Option<Self> {
        let sandbox_exec = PathBuf::from("/usr/bin/sandbox-exec");
        if !sandbox_exec.is_file() {
            return None;
        }
        let state_dir = polyclave_os::canonical_real_path(state_dir).ok()?;
        let home_dir =
            crate::user_home_dir().and_then(|home| polyclave_os::canonical_real_path(&home).ok());
        let dsh_home = crate::default_vendor_source(Vendor::Dsh)
            .map(|dir| polyclave_os::canonical_real_path(&dir).unwrap_or(dir));
        let proxy_urls = [
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| !v.trim().is_empty())
        .collect();
        Some(Self {
            sandbox_exec,
            state_dir,
            home_dir,
            dsh_home,
            proxy_urls,
        })
    }

    pub fn with_home_dir(mut self, home_dir: PathBuf) -> Self {
        self.home_dir = Some(polyclave_os::canonical_real_path(&home_dir).unwrap_or(home_dir));
        self
    }

    pub fn with_dsh_home(mut self, dsh_home: PathBuf) -> Self {
        self.dsh_home = Some(polyclave_os::canonical_real_path(&dsh_home).unwrap_or(dsh_home));
        self
    }

    pub fn with_proxy_urls(mut self, proxy_urls: Vec<String>) -> Self {
        self.proxy_urls = proxy_urls;
        self
    }

    fn isolated_home_for(&self, vendor: Vendor) -> PathBuf {
        self.state_dir
            .join("isolated-homes")
            .join(crate::vendor_capabilities(vendor).cli_name)
    }

    fn parse_host_port(raw: &str) -> Option<(String, u16)> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains(['"', '\\', '\0', '\n', '\r', ' ', '\t', '*']) {
            return None;
        }
        let (scheme, rest) = match trimmed.split_once("://") {
            Some((s, r)) => (Some(s.to_ascii_lowercase()), r),
            None => (None, trimmed),
        };
        let authority = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
        let host_port = authority.split(['/', '?', '#']).next()?;
        if host_port.is_empty() {
            return None;
        }
        let default_port = match scheme.as_deref() {
            Some("http") => Some(80u16),
            Some("https") => Some(443u16),
            Some("socks4" | "socks4a" | "socks5" | "socks5h") => Some(1080u16),
            _ => None,
        };
        let (host, port) = if let Some(stripped) = host_port.strip_prefix('[') {
            let (h, after) = stripped.split_once(']')?;
            let p = if let Some(p_str) = after.strip_prefix(':') {
                p_str.parse::<u16>().ok()?
            } else if after.is_empty() {
                default_port?
            } else {
                return None;
            };
            (h, p)
        } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
            if h.contains(':') {
                return None;
            }
            (h, p_str.parse::<u16>().ok()?)
        } else {
            (host_port, default_port?)
        };
        if port == 0 || host.is_empty() {
            return None;
        }
        Some((host.to_owned(), port))
    }

    fn parse_proxy_sbpl_rule(raw: &str) -> Option<String> {
        let (host, port) = Self::parse_host_port(raw)?;
        if host.eq_ignore_ascii_case("localhost") {
            return Some(format!("(remote tcp \"localhost:{port}\")"));
        }
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            if ip.is_loopback() {
                return Some(format!("(remote tcp \"localhost:{port}\")"));
            }
            return Some(format!(
                "(require-all (remote tcp \"*:{port}\") (require-not (remote ip \"localhost:*\")))"
            ));
        }
        if !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        {
            return None;
        }
        Some(format!(
            "(require-all (remote tcp \"*:{port}\") (require-not (remote ip \"localhost:*\")))"
        ))
    }

    fn parse_loopback_base_url_port(raw: &str) -> Option<u16> {
        let (host, port) = Self::parse_host_port(raw)?;
        if host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        {
            Some(port)
        } else {
            None
        }
    }

    fn extract_yaml_scalar(raw: &str) -> &str {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix('"') {
            return rest.split('"').next().unwrap_or("");
        }
        if let Some(rest) = trimmed.strip_prefix('\'') {
            return rest.split('\'').next().unwrap_or("");
        }
        trimmed.split('#').next().unwrap_or("").trim()
    }

    fn dsh_loopback_ports(&self) -> Vec<u16> {
        let Some(dsh_home) = &self.dsh_home else {
            return Vec::new();
        };
        let patch_path = dsh_home
            .join("profiles")
            .join("headless")
            .join("cordis.patch.yml");
        let Ok(contents) = std::fs::read_to_string(patch_path) else {
            return Vec::new();
        };
        let mut ports = Vec::new();
        for line in contents.lines() {
            let trimmed = line.trim_start();
            let without_dash = trimmed
                .strip_prefix("- ")
                .map(str::trim_start)
                .unwrap_or(trimmed);
            let Some(rest) = without_dash.strip_prefix("baseURL:") else {
                continue;
            };
            let url = Self::extract_yaml_scalar(rest);
            if let Some(port) = Self::parse_loopback_base_url_port(url) {
                if !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
        ports
    }

    fn escape_sbpl_path(path: &Path) -> Result<String, Error> {
        let s = path.to_str().ok_or(Error::Invalid)?;
        if s.is_empty() || s.contains(['"', '\\', '\0', '\n', '\r']) {
            return Err(Error::Invalid);
        }
        Ok(s.to_owned())
    }

    pub fn build_profile(&self, roots: &[PathBuf]) -> Result<String, Error> {
        self.profile_for_vendor(Vendor::Claude, roots, None, None, None)
    }

    fn profile_for_vendor(
        &self,
        vendor: Vendor,
        roots: &[PathBuf],
        config: Option<&Path>,
        mcp_port: Option<u16>,
        dev_ports: Option<(u16, u16)>,
    ) -> Result<String, Error> {
        if roots.is_empty() {
            return Err(Error::Invalid);
        }
        let state = Self::escape_sbpl_path(&self.state_dir)?;
        let isolated_home = Self::escape_sbpl_path(&self.isolated_home_for(vendor))?;
        let mut write_roots = format!("(subpath \"{isolated_home}\")");
        for root in roots {
            let escaped = Self::escape_sbpl_path(root)?;
            write_roots.push_str(&format!(" (subpath \"{escaped}\")"));
        }
        let mut state_read_exceptions = write_roots.clone();
        let mut allowed_paths: Vec<PathBuf> = vec![self.isolated_home_for(vendor)];
        allowed_paths.extend(roots.iter().cloned());
        if let Some(config) = config {
            let canon_config = canonical_real_path(config).ok().or_else(|| {
                Some(
                    canonical_real_path(config.parent()?)
                        .ok()?
                        .join(config.file_name()?),
                )
            });
            let config_path = canon_config.clone().unwrap_or_else(|| config.to_path_buf());
            let config = Self::escape_sbpl_path(&config_path)?;
            state_read_exceptions.push_str(&format!(" (literal \"{config}\")"));
            allowed_paths.push(config_path);
        }
        // Runtimes resolve real paths and stat every parent directory, so the
        // directories between the state root and each allowed path must be
        // stat-able. Only metadata: their contents and listings stay denied.
        let state_metadata = self.state_ancestor_literals(&allowed_paths)?;
        let mut sensitive_reads = String::from(
            "(subpath \"/Library/Keychains\") (subpath \"/System/Library/Keychains\")",
        );
        if let Some(home) = &self.home_dir {
            for entry in VENDOR_CREDENTIAL_PATHS {
                if entry.vendor == vendor {
                    continue;
                }
                for rel in entry.home_subpaths {
                    let path = Self::escape_sbpl_path(&home.join(rel))?;
                    sensitive_reads.push_str(&format!(" (subpath \"{path}\")"));
                }
                for rel in entry.home_literals {
                    let path = Self::escape_sbpl_path(&home.join(rel))?;
                    sensitive_reads.push_str(&format!(" (literal \"{path}\")"));
                }
            }
            for rel in ALWAYS_DENIED_HOME_SUBPATHS {
                let path = Self::escape_sbpl_path(&home.join(rel))?;
                sensitive_reads.push_str(&format!(" (subpath \"{path}\")"));
            }
            for rel in ALWAYS_DENIED_HOME_LITERALS {
                let path = Self::escape_sbpl_path(&home.join(rel))?;
                sensitive_reads.push_str(&format!(" (literal \"{path}\")"));
            }
        }
        if vendor != Vendor::Dsh {
            if let Some(dsh_home) = &self.dsh_home {
                let default_dsh = self.home_dir.as_ref().map(|h| h.join(".dsh"));
                if default_dsh.as_ref() != Some(dsh_home) {
                    let path = Self::escape_sbpl_path(dsh_home)?;
                    sensitive_reads.push_str(&format!(" (subpath \"{path}\")"));
                }
            }
        }
        let mut loopback_rules = Vec::new();
        if let Some(port) = mcp_port {
            loopback_rules.push(format!("(remote tcp \"localhost:{port}\")"));
        }
        if vendor == Vendor::Dsh {
            for port in self.dsh_loopback_ports() {
                let rule = format!("(remote tcp \"localhost:{port}\")");
                if !loopback_rules.contains(&rule) {
                    loopback_rules.push(rule);
                }
            }
        }
        if let Some((start, end)) = dev_ports {
            for port in start..=end {
                let rule = format!("(remote tcp \"localhost:{port}\")");
                if !loopback_rules.contains(&rule) {
                    loopback_rules.push(rule);
                }
            }
        }
        // agy's language server binds an OS-chosen ephemeral port (127.0.0.1:0)
        // and `agy` / `agy acp` has no CLI flag to pin it (see PLAN-ISSUES.md),
        // so agy keeps wildcard outbound loopback while other vendors are
        // restricted to their MCP port and reserved dev range.
        if vendor == Vendor::Agy {
            loopback_rules.push("(remote tcp \"localhost:*\")".to_owned());
        }
        // agy and dsh run shell commands through a pseudo-terminal. Allow only
        // terminals the sandboxed process allocates itself (the pty extension),
        // never another session's /dev/ttys*.
        let pty = if matches!(vendor, Vendor::Agy | Vendor::Dsh) {
            "(allow pseudo-tty)\n\
             (allow file-read* file-write* file-ioctl (literal \"/dev/ptmx\"))\n\
             (allow file-read* file-write* file-ioctl (require-all (regex #\"^/dev/ttys[0-9]+$\") (extension \"com.apple.sandbox.pty\")))\n"
        } else {
            ""
        };
        let loopback = if loopback_rules.is_empty() {
            String::new()
        } else {
            format!(" {}", loopback_rules.join(" "))
        };
        let mut proxy_rules = Vec::new();
        for raw in &self.proxy_urls {
            if let Some(rule) = Self::parse_proxy_sbpl_rule(raw) {
                if !proxy_rules.contains(&rule) {
                    proxy_rules.push(rule);
                }
            }
        }
        let proxies = if proxy_rules.is_empty() {
            String::new()
        } else {
            format!(" {}", proxy_rules.join(" "))
        };
        Ok(format!(
            "(version 1)\n\
             (deny default)\n\
             (allow process*)\n\
             (allow sysctl-read)\n\
             (allow mach-lookup)\n\
             (allow ipc-posix*)\n\
             (allow signal (target same-sandbox))\n\
             (allow file-read*)\n\
             (deny file-read* (require-all (subpath \"{state}\")\n\
                  (require-not (require-any {state_read_exceptions}))))\n\
             (allow file-read-metadata {state_metadata})\n\
             (deny file-read* {sensitive_reads})\n\
             (allow network-bind (local ip \"localhost:*\"))\n\
             (allow network-inbound (local ip \"localhost:*\"))\n\
             (deny file-read* (regex #\"^/dev/ttys[0-9]+$\"))\n\
             {pty}\
             (allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") {write_roots})\n\
             (allow network-outbound{loopback}{proxies}\n\
                  (remote unix-socket (path-literal \"/private/var/run/mDNSResponder\"))\n\
                  (require-all (remote tcp \"*:80\") (require-not (remote ip \"localhost:*\")))\n\
                  (require-all (remote tcp \"*:443\") (require-not (remote ip \"localhost:*\")))\n\
                  (require-all (remote udp \"*:53\") (require-not (remote ip \"localhost:*\"))))"
        ))
    }

    /// `(literal ...)` rules for the state directory and every directory between
    /// it and each allowed path, so those directories can be stat'ed.
    fn state_ancestor_literals(&self, allowed: &[PathBuf]) -> Result<String, Error> {
        let mut dirs: Vec<PathBuf> = vec![self.state_dir.clone()];
        for path in allowed {
            let Ok(rest) = path.strip_prefix(&self.state_dir) else {
                continue;
            };
            let mut current = self.state_dir.clone();
            let components: Vec<_> = rest.components().collect();
            for component in components.iter().take(components.len().saturating_sub(1)) {
                current.push(component);
                if !dirs.contains(&current) {
                    dirs.push(current.clone());
                }
            }
        }
        let mut out = Vec::with_capacity(dirs.len());
        for dir in &dirs {
            out.push(format!("(literal \"{}\")", Self::escape_sbpl_path(dir)?));
        }
        Ok(out.join(" "))
    }

    fn wrap(&self, worker: &Path, args: &[OsString], profile: String) -> (PathBuf, Vec<OsString>) {
        let mut out = Vec::with_capacity(args.len() + 3);
        out.push(OsString::from("-p"));
        out.push(OsString::from(profile));
        out.push(worker.as_os_str().to_owned());
        out.extend(args.iter().cloned());
        (self.sandbox_exec.clone(), out)
    }
}

#[cfg(target_os = "macos")]
impl WorkerIsolation for MacosSeatbeltIsolation {
    fn verified_command(
        &self,
        worker: &Path,
        args: &[OsString],
        roots: &[PathBuf],
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        Ok(self.wrap(worker, args, self.build_profile(roots)?))
    }

    fn verified_worker_command_for(
        &self,
        vendor: Vendor,
        worker: &Path,
        args: &[OsString],
        roots: &[PathBuf],
        config: Option<&Path>,
        mcp_url: &str,
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        let port = mcp_url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|url| url.strip_suffix("/mcp"))
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port != 0)
            .ok_or(Error::Invalid)?;
        let write_roots = if vendor == Vendor::Claude {
            let [worktree, staging] = roots else {
                return Err(Error::Invalid);
            };
            let isolated_home = self.isolated_home_for(vendor);
            let uid = std::fs::metadata(&isolated_home)
                .or_else(|_| std::fs::metadata(&self.state_dir))
                .map_err(|_| Error::Invalid)?
                .uid();
            // Claude Code's Bash tool writes shell state under /private/tmp/claude-<uid>/
            // regardless of TMPDIR; allow only that per-UID directory so Bash works inside Seatbelt.
            let claude_uid_tmp = PathBuf::from(format!("/private/tmp/claude-{uid}"));
            vec![
                worktree.clone(),
                staging.join("polyclave-tmp"),
                claude_uid_tmp,
            ]
        } else {
            let [worktree, staging, scratch] = roots else {
                return Err(Error::Invalid);
            };
            vec![
                worktree.clone(),
                staging.join("polyclave-tmp"),
                scratch.clone(),
            ]
        };
        let dev_ports = crate::dev_port_range_for_worktree(&roots[0]);
        let mut profile =
            self.profile_for_vendor(vendor, &write_roots, config, Some(port), Some(dev_ports))?;
        let git = Self::escape_sbpl_path(&roots[0].join(".git"))?;
        profile.push_str(&format!("\n(deny file-write* (subpath \"{git}\"))"));
        Ok(self.wrap(worker, args, profile))
    }
}

pub fn default_worker_isolation(state_dir: &Path) -> Option<Arc<dyn WorkerIsolation>> {
    #[cfg(target_os = "macos")]
    {
        MacosSeatbeltIsolation::detect(state_dir).map(|s| Arc::new(s) as Arc<dyn WorkerIsolation>)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state_dir;
        None
    }
}

pub fn claude_args(config: &Path, id: Uuid, resume: bool, model: Option<&str>) -> Vec<OsString> {
    let mut args = [
        "-p",
        "--verbose",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        "--permission-mode",
        "bypassPermissions",
        "--strict-mcp-config",
        "--setting-sources",
        "",
    ]
    .map(OsString::from)
    .to_vec();
    push_option(&mut args, "--mcp-config", config);
    push_option(
        &mut args,
        if resume { "--resume" } else { "--session-id" },
        id.to_string(),
    );
    if let Some(model) = model {
        push_option(&mut args, "--model", model);
    }
    args
}

pub fn claude_effort_args(effort: ReasoningEffort) -> [OsString; 2] {
    ["--effort".into(), crate::effort_level(effort).into()]
}

/// Copies `<session_id>.jsonl` into `<isolated-claude>/projects/<encoded_new_cwd>/`
/// when a revision Attempt inherits a session from an earlier worktree so
/// `claude --resume <session_id>` can find it and hit the prompt cache.
pub fn sync_claude_session_for_worktree(state_dir: &Path, new_cwd: &Path, session_id: &str) {
    if session_id.trim().is_empty() || session_id.contains(['/', '\\', '\0']) {
        return;
    }
    let Ok(isolated) = prepare_isolated_home(state_dir, Vendor::Claude) else {
        return;
    };
    let projects = isolated.join("projects");
    let canonical_cwd = canonical_real_path(new_cwd).unwrap_or_else(|_| new_cwd.to_path_buf());
    let encoded: String = canonical_cwd
        .to_string_lossy()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '.') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let dst_dir = projects.join(encoded);
    let file_name = format!("{session_id}.jsonl");
    let dst_file = dst_dir.join(&file_name);
    if dst_file.is_file() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return;
    };
    for entry in entries.flatten() {
        let candidate = entry.path().join(&file_name);
        if candidate.is_file() {
            let _ = create_private_dir(&dst_dir);
            let _ = std::fs::copy(&candidate, &dst_file);
            break;
        }
    }
}

pub fn claude_worker(
    ctx: &WorkerContext<'_>,
    new_id: Uuid,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    let isolation = isolation.ok_or(Error::IsolationUnavailable(Vendor::Claude))?;
    let paths = roots(ctx)?;
    let config = tmp_config_path(ctx.state_dir, ctx.turn_id);
    let id = ctx
        .thread
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| Error::Invalid)?
        .unwrap_or(new_id);
    let mut args = claude_args(&config, id, ctx.thread.is_some(), ctx.model);
    args.extend(
        ctx.reasoning_effort
            .into_iter()
            .flat_map(claude_effort_args),
    );
    let (executable, args) = isolation.verified_worker_command_for(
        Vendor::Claude,
        &resolve_cli_binary(ctx.executable)?,
        &args,
        &paths,
        Some(&config),
        ctx.mcp_url,
    )?;
    let mut env = base_environment();
    apply_staging_temp_env(&paths[1], &mut env, &["CLAUDE_CODE_TMPDIR"])?;
    crate::apply_dev_ports_env(&paths[0], &mut env);
    env.push((
        "CLAUDE_CONFIG_DIR".into(),
        prepare_isolated_home(ctx.state_dir, Vendor::Claude)?.into_os_string(),
    ));
    env.push((
        "CLAUDE_SECURESTORAGE_CONFIG_DIR".into(),
        claude_secure_storage_dir(),
    ));
    env.extend(crate::claude_auth_environment());
    let payload = json!({"mcpServers":{"host":{"type":"http","url":ctx.mcp_url,
        "headers":{"Authorization":format!("Bearer {}",ctx.token)}}}});
    write_private_file(
        &config,
        &serde_json::to_vec(&payload).map_err(|_| Error::Invalid)?,
    )?;
    Ok(WorkerCommand {
        executable,
        args,
        env,
        cwd: paths[0].clone(),
    })
}

pub fn parse_claude(line: &str) -> Option<AgentEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "system" if v["subtype"] == "init" => Some(AgentEvent::Session {
            id: v["session_id"].as_str()?.into(),
        }),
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
        "assistant" => {
            let content = v["message"]["content"].as_array()?;
            let mut text = String::new();
            for block in content {
                if block["type"] == "text" {
                    if let Some(part) = block["text"].as_str() {
                        text.push_str(part);
                    }
                }
            }
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "result" => {
            let is_error = v["is_error"].as_bool().unwrap_or_else(|| {
                v["subtype"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("error"))
            });
            Some(AgentEvent::Finished { success: !is_error })
        }
        _ => None,
    }
}
