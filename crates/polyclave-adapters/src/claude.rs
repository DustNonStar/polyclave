use crate::{
    apply_reviewer_build_env, apply_staging_temp_env, base_environment, claude_secure_storage_dir,
    push_option, roots, tmp_config_path, Error, WorkerCommand, WorkerContext, WorkerIsolation,
};
use polyclave_os::{
    canonical_real_path, create_private_dir, private_fs::Dir, resolve_cli_binary,
    write_private_file,
};
use polyclave_proto::{AgentEvent, ReasoningEffort, Vendor};
use serde_json::{json, Value};
#[cfg(target_os = "macos")]
use std::os::unix::fs::MetadataExt;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[cfg(target_os = "macos")]
const ALWAYS_DENIED_HOME_SUBPATHS: &[&str] = &[
    ".minimax",
    ".ssh",
    ".config/gh",
    ".aws",
    ".gnupg",
    ".kube",
    ".config/gcloud",
    ".config/op",
    "Library/Group Containers",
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
    ".claude.json",
    ".netrc",
    ".docker/config.json",
    ".config/git/credentials",
    ".pypirc",
    ".git-credentials",
    ".zsh_history",
    ".bash_history",
];

#[cfg(target_os = "macos")]
#[derive(Clone, Debug)]
pub struct HostCheckSandboxPaths {
    pub worktree: PathBuf,
    pub cargo_target_dir: Option<PathBuf>,
    pub scratch_home: PathBuf,
    pub scratch_tmpdir: PathBuf,
    pub read_only_paths: Vec<PathBuf>,
    pub denied_read_paths: Vec<PathBuf>,
}

#[cfg(target_os = "macos")]
struct SeatbeltProfileSpec<'a> {
    write_roots: &'a [PathBuf],
    read_only_subpaths: &'a [PathBuf],
    read_only_literals: &'a [PathBuf],
    extra_denied_reads: &'a [PathBuf],
    exempt_vendor_credentials: Option<Vendor>,
    allow_home_by_default: bool,
    allow_network: bool,
    pty: bool,
    loopback_rules: &'a [String],
    proxy_rules: &'a [String],
    deny_write_subpath: Option<&'a Path>,
}

#[cfg(target_os = "macos")]
fn canonical_or_parent_join(path: &Path) -> Result<PathBuf, Error> {
    if let Ok(canon) = canonical_real_path(path) {
        return Ok(canon);
    }
    let Some(parent) = path.parent() else {
        return Err(Error::Invalid);
    };
    let Some(name) = path.file_name() else {
        return Err(Error::Invalid);
    };
    canonical_real_path(parent)
        .map(|p| p.join(name))
        .map_err(|_| Error::Invalid)
}

#[cfg(target_os = "macos")]
pub struct MacosSeatbeltIsolation {
    sandbox_exec: PathBuf,
    state_dir: PathBuf,
    home_dir: PathBuf,
    explicit_home: bool,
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
        let home = crate::user_home_dir()?;
        if !home.is_absolute() {
            return None;
        }
        let home_dir = canonical_real_path(&home).ok()?;
        if home_dir.parent().is_none() || !home_dir.is_dir() {
            return None;
        }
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
            explicit_home: false,
            dsh_home: None,
            proxy_urls,
        })
    }

    /// Supply a synthetic home for Worker policy fixtures. Host checks
    /// still deny configured real sources outside the supplied home.
    pub fn with_home_dir(mut self, home_dir: PathBuf) -> Self {
        self.home_dir = home_dir;
        self.explicit_home = true;
        self
    }

    pub fn with_dsh_home(mut self, dsh_home: PathBuf) -> Self {
        self.dsh_home = Some(dsh_home);
        self
    }

    pub fn with_proxy_urls(mut self, proxy_urls: Vec<String>) -> Self {
        self.proxy_urls = proxy_urls;
        self
    }

    fn sources(&self, vendor: Vendor, host_check: bool) -> Vec<PathBuf> {
        crate::vendor_sources(vendor, Some(&self.home_dir), |key| {
            if key == "DSH_HOME" && self.dsh_home.is_some() {
                return self.dsh_home.clone().map(PathBuf::into_os_string);
            }
            if self.explicit_home && !host_check {
                return None;
            }
            std::env::var_os(key)
        })
    }

    fn vendor_read_rules(
        &self,
        spec: &SeatbeltProfileSpec<'_>,
        denied: &mut String,
    ) -> Result<String, Error> {
        let active = spec.exempt_vendor_credentials;
        let mut other = Vec::new();
        let mut own = None;
        let mut own_parents = Vec::new();
        for vendor in crate::ALL_VENDORS {
            let mut seen = Vec::new();
            for source in self.sources(vendor, !spec.allow_home_by_default) {
                let root = crate::resolved_root(&source, vendor)?;
                if seen.contains(&root) {
                    continue;
                }
                if Some(vendor) == active && seen.is_empty() {
                    own = Some((vendor, root.clone()));
                } else if Some(vendor) == active && seen[0].starts_with(&root) {
                    // A dedicated profile inside the conventional directory
                    // can keep its own login without exposing its siblings.
                    own_parents.push(root.clone());
                } else {
                    denied.push_str(&format!(
                        " (subpath \"{}\")",
                        Self::escape_sbpl_path(&root)?
                    ));
                    for name in crate::credential_entries(vendor) {
                        let entry = root.join(name);
                        if entry.try_exists()? {
                            let target = canonical_real_path(&entry)?;
                            if !target.starts_with(&root) {
                                denied.push_str(&format!(
                                    " (literal \"{}\")",
                                    Self::escape_sbpl_path(&target)?
                                ));
                            }
                        }
                    }
                    other.push(root.clone());
                }
                seen.push(root);
            }
        }
        // AGY uses its native login keychain. Do not infer authorization to
        // any other service from this file permission.
        if active != Some(Vendor::Agy) {
            let keychain = Self::escape_sbpl_path(&self.home_dir.join("Library/Keychains"))?;
            denied.push_str(&format!(" (subpath \"{keychain}\")"));
        }
        let Some((vendor, root)) = own else {
            return Ok(String::new());
        };
        if other
            .iter()
            .any(|p| root.starts_with(p) || p.starts_with(&root))
        {
            return Err(Error::VendorSource(vendor));
        }

        // No blanket same-vendor exemption. Keep only provisioning targets,
        // not user history, settings or other MCP registrations.
        let mut files: Vec<_> = crate::credential_entries(vendor)
            .iter()
            .map(|name| root.join(name))
            .collect();
        if vendor == Vendor::Dsh {
            files.push(root.join("profiles/headless/cordis.patch.yml"));
        }
        let mut exceptions = Vec::new();
        for path in &files {
            if path.try_exists()? && (canonical_real_path(path)? != *path || !path.is_file()) {
                return Err(Error::VendorSource(vendor));
            }
            exceptions.push(format!("(literal \"{}\")", Self::escape_sbpl_path(path)?));
        }
        exceptions.push(format!(
            "(subpath \"{}\")",
            Self::escape_sbpl_path(&root.join("skills"))?
        ));
        // An explicitly selected isolated login shares its *path* with
        // the host transcript store. Keep only this launch's project.
        if vendor == Vendor::Claude && root == self.isolated_home_for(vendor) {
            let projects = root.join("projects");
            for project in spec
                .write_roots
                .iter()
                .filter(|p| p.parent() == Some(projects.as_path()))
            {
                exceptions.push(format!(
                    "(subpath \"{}\")",
                    Self::escape_sbpl_path(project)?
                ));
                files.push(project.clone());
            }
        }
        let metadata = Self::ancestor_literals(&root, &files)?;
        let mut rules = String::new();
        for parent in own_parents {
            rules.push_str(&format!(
                "(deny file-read* (require-all (subpath \"{}\") (require-not (subpath \"{}\"))))\n\
                 (allow file-read-metadata {})\n",
                Self::escape_sbpl_path(&parent)?,
                Self::escape_sbpl_path(&root)?,
                Self::ancestor_literals(&parent, std::slice::from_ref(&root))?
            ));
        }
        Ok(format!(
            "{rules}(deny file-read* (require-all (subpath \"{}\") (require-not (require-any {}))))\n\
             (allow file-read-metadata {metadata})\n",
            Self::escape_sbpl_path(&root)?,
            exceptions.join(" ")
        ))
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

    fn dsh_loopback_ports(dsh_home: &Path) -> Vec<u16> {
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
        self.profile_for_vendor(Vendor::Claude, roots, None, None, None, false)
    }

    /// Build the macOS Seatbelt profile for a single host-side PR-gate check.
    ///
    /// Reuses the Worker Seatbelt renderer while tightening the profile for
    /// host checks: all network access (including loopback) is denied, the real
    /// home directory and credential stores are unreadable except explicit
    /// read-only toolchain/repo paths, and only the disposable worktree, shared
    /// Cargo cache, scratch HOME, and scratch TMPDIR are writable.
    pub fn build_host_check_profile(&self, paths: &HostCheckSandboxPaths) -> Result<String, Error> {
        let worktree = canonical_or_parent_join(&paths.worktree)?;
        let scratch_home = canonical_or_parent_join(&paths.scratch_home)?;
        let scratch_tmpdir = canonical_or_parent_join(&paths.scratch_tmpdir)?;
        let mut write_roots = vec![worktree.clone(), scratch_home, scratch_tmpdir];
        if let Some(target_dir) = &paths.cargo_target_dir {
            write_roots.push(canonical_or_parent_join(target_dir)?);
        }
        let mut read_only_subpaths = Vec::with_capacity(paths.read_only_paths.len());
        for p in &paths.read_only_paths {
            let canon = canonical_or_parent_join(p).unwrap_or_else(|_| p.clone());
            if !read_only_subpaths.contains(&canon) {
                read_only_subpaths.push(canon);
            }
        }
        let mut extra_denied_reads = Vec::with_capacity(paths.denied_read_paths.len());
        for p in &paths.denied_read_paths {
            let canon = canonical_or_parent_join(p).unwrap_or_else(|_| p.clone());
            if !extra_denied_reads.contains(&canon) {
                extra_denied_reads.push(canon);
            }
        }
        let git_subpath = worktree.join(".git");
        self.render_seatbelt_profile(&SeatbeltProfileSpec {
            write_roots: &write_roots,
            read_only_subpaths: &read_only_subpaths,
            read_only_literals: &[],
            extra_denied_reads: &extra_denied_reads,
            exempt_vendor_credentials: None,
            allow_home_by_default: false,
            allow_network: false,
            pty: false,
            loopback_rules: &[],
            proxy_rules: &[],
            deny_write_subpath: Some(&git_subpath),
        })
    }

    pub fn wrap_host_check(
        &self,
        program: &Path,
        args: &[OsString],
        paths: &HostCheckSandboxPaths,
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        let profile = self.build_host_check_profile(paths)?;
        Ok(self.wrap(program, args, profile))
    }

    fn profile_for_vendor(
        &self,
        vendor: Vendor,
        roots: &[PathBuf],
        config: Option<&Path>,
        mcp_port: Option<u16>,
        dev_ports: Option<(u16, u16)>,
        first_root_read_only: bool,
    ) -> Result<String, Error> {
        let home = if vendor == Vendor::Mcode && first_root_read_only {
            self.state_dir.join("isolated-homes").join("mcode-reviewer")
        } else {
            self.isolated_home_for(vendor)
        };
        self.profile_for_roots(
            vendor,
            &home,
            roots,
            config,
            mcp_port,
            dev_ports,
            first_root_read_only,
        )
    }

    /// The reviewer profile over explicit roots.
    ///
    /// `home` is the agent's isolated home (always writable) and `roots[0]` the
    /// worktree; the remaining roots are the further writable roots. With
    /// `first_root_read_only` the worktree is readable only: that is the mcode
    /// Reviewer (`mcode_acp_reviewer`) and every one-shot reviewer.
    #[allow(clippy::too_many_arguments)]
    fn profile_for_roots(
        &self,
        vendor: Vendor,
        home: &Path,
        roots: &[PathBuf],
        config: Option<&Path>,
        mcp_port: Option<u16>,
        dev_ports: Option<(u16, u16)>,
        first_root_read_only: bool,
    ) -> Result<String, Error> {
        if roots.is_empty() {
            return Err(Error::Invalid);
        }
        let mut write_roots = Vec::with_capacity(roots.len() + 1);
        let mut read_only_subpaths = Vec::new();
        if vendor == Vendor::Claude {
            read_only_subpaths.push(home.join("skills"));
        } else {
            write_roots.push(home.to_path_buf());
        }
        write_roots.extend(roots.iter().cloned());

        if first_root_read_only {
            // The first root is the worktree (readable, never writable); the
            // remaining roots are staging tmp, scratch and optional
            // `.mcode-active` (mcode Reviewer) or the per-call scratch and the
            // launcher's `.mcode-active` (one-shot). For a writable worktree
            // (mcode Worker, agy, claude, dsh), it stays in `write_roots` while
            // `<worktree>/.git` is still denied by the caller.
            if let Some((worktree, writable)) = roots.split_first() {
                write_roots.clear();
                if vendor != Vendor::Claude {
                    write_roots.push(home.to_path_buf());
                }
                write_roots.extend(writable.iter().cloned());
                read_only_subpaths.push(worktree.clone());
            }
        }

        let mut read_only_literals = Vec::new();
        if vendor == Vendor::Claude {
            // The native login can be provisioned in the isolated home itself.
            let home = self.isolated_home_for(vendor);
            if crate::resolved_root(&self.sources(vendor, false)[0], vendor)? == home {
                read_only_literals.push(home.join(".credentials.json"));
            }
        }
        if let Some(config) = config {
            let config_path =
                canonical_or_parent_join(config).unwrap_or_else(|_| config.to_path_buf());
            read_only_literals.push(config_path);
        }

        let mut loopback_rules = Vec::new();
        if let Some(port) = mcp_port {
            loopback_rules.push(format!("(remote tcp \"localhost:{port}\")"));
        }
        if vendor == Vendor::Dsh {
            let source = self.sources(Vendor::Dsh, false);
            for port in Self::dsh_loopback_ports(&crate::resolved_root(&source[0], vendor)?) {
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
        let mut proxy_rules = Vec::new();
        for raw in &self.proxy_urls {
            if let Some(rule) = Self::parse_proxy_sbpl_rule(raw) {
                if !proxy_rules.contains(&rule) {
                    proxy_rules.push(rule);
                }
            }
        }

        self.render_seatbelt_profile(&SeatbeltProfileSpec {
            write_roots: &write_roots,
            read_only_subpaths: &read_only_subpaths,
            read_only_literals: &read_only_literals,
            extra_denied_reads: &[],
            exempt_vendor_credentials: (vendor != Vendor::Mcode).then_some(vendor),
            allow_home_by_default: true,
            allow_network: true,
            pty: matches!(vendor, Vendor::Agy | Vendor::Dsh),
            loopback_rules: &loopback_rules,
            proxy_rules: &proxy_rules,
            deny_write_subpath: None,
        })
    }

    fn render_seatbelt_profile(&self, spec: &SeatbeltProfileSpec<'_>) -> Result<String, Error> {
        let state = Self::escape_sbpl_path(&self.state_dir)?;
        let mut write_root_clauses = Vec::with_capacity(spec.write_roots.len());
        let mut state_exception_clauses = Vec::new();
        let mut allowed_paths: Vec<PathBuf> = Vec::new();

        for root in spec.write_roots {
            let escaped = Self::escape_sbpl_path(root)?;
            write_root_clauses.push(format!("(subpath \"{escaped}\")"));
            if root != &self.state_dir {
                state_exception_clauses.push(format!("(subpath \"{escaped}\")"));
                allowed_paths.push(root.clone());
            }
        }
        let write_roots = write_root_clauses.join(" ");

        for path in spec.read_only_subpaths {
            if path == &self.state_dir {
                continue;
            }
            let escaped = Self::escape_sbpl_path(path)?;
            let clause = format!("(subpath \"{escaped}\")");
            if !state_exception_clauses.contains(&clause) {
                state_exception_clauses.push(clause);
            }
            if !allowed_paths.contains(path) {
                allowed_paths.push(path.clone());
            }
        }
        for path in spec.read_only_literals {
            if path == &self.state_dir {
                continue;
            }
            let escaped = Self::escape_sbpl_path(path)?;
            let clause = format!("(literal \"{escaped}\")");
            if !state_exception_clauses.contains(&clause) {
                state_exception_clauses.push(clause);
            }
            if !allowed_paths.contains(path) {
                allowed_paths.push(path.clone());
            }
        }

        let state_read_rule = if state_exception_clauses.is_empty() {
            format!("(deny file-read* (subpath \"{state}\"))\n")
        } else {
            // Runtimes resolve real paths and stat every parent directory, so the
            // directories between the state root and each allowed path must be
            // stat-able. Only metadata: their contents and listings stay denied.
            let state_metadata = Self::ancestor_literals(&self.state_dir, &allowed_paths)?;
            let state_read_exceptions = state_exception_clauses.join(" ");
            format!(
                "(deny file-read* (require-all (subpath \"{state}\")\n\
                      (require-not (require-any {state_read_exceptions}))))\n\
                 (allow file-read-metadata {state_metadata})\n"
            )
        };

        let home = &canonical_real_path(&self.home_dir)?;
        if !self.home_dir.is_absolute() || home.parent().is_none() || !home.is_dir() {
            return Err(Error::Invalid);
        }
        let home_read_rule = if !spec.allow_home_by_default {
            let home_escaped = Self::escape_sbpl_path(home)?;
            let mut home_exception_clauses = Vec::new();
            let mut home_allowed_paths = Vec::new();
            for path in spec
                .write_roots
                .iter()
                .chain(spec.read_only_subpaths.iter())
            {
                if path != home && path.strip_prefix(home).is_ok() {
                    let escaped = Self::escape_sbpl_path(path)?;
                    let clause = format!("(subpath \"{escaped}\")");
                    if !home_exception_clauses.contains(&clause) {
                        home_exception_clauses.push(clause);
                    }
                    if !home_allowed_paths.contains(path) {
                        home_allowed_paths.push(path.clone());
                    }
                }
            }
            for path in spec.read_only_literals {
                if path != home && path.strip_prefix(home).is_ok() {
                    let escaped = Self::escape_sbpl_path(path)?;
                    let clause = format!("(literal \"{escaped}\")");
                    if !home_exception_clauses.contains(&clause) {
                        home_exception_clauses.push(clause);
                    }
                    if !home_allowed_paths.contains(path) {
                        home_allowed_paths.push(path.clone());
                    }
                }
            }
            if home_exception_clauses.is_empty() {
                format!("(deny file-read* (subpath \"{home_escaped}\"))\n")
            } else {
                let home_metadata = Self::ancestor_literals(home, &home_allowed_paths)?;
                let home_exceptions = home_exception_clauses.join(" ");
                format!(
                    "(deny file-read* (require-all (subpath \"{home_escaped}\")\n\
                              (require-not (require-any {home_exceptions}))))\n\
                         (allow file-read-metadata {home_metadata})\n"
                )
            }
        } else {
            String::new()
        };

        let mut sensitive_reads = String::from(
            "(subpath \"/Library/Keychains\") (subpath \"/System/Library/Keychains\")",
        );
        let own_read_rule = self.vendor_read_rules(spec, &mut sensitive_reads)?;
        for rel in ALWAYS_DENIED_HOME_SUBPATHS {
            let path = Self::escape_sbpl_path(&home.join(rel))?;
            sensitive_reads.push_str(&format!(" (subpath \"{path}\")"));
        }
        for rel in ALWAYS_DENIED_HOME_LITERALS {
            let path = Self::escape_sbpl_path(&home.join(rel))?;
            sensitive_reads.push_str(&format!(" (literal \"{path}\")"));
        }
        // Keep Cargo's registry cache and package manager settings readable.
        let cargo = Self::escape_sbpl_path(&home.join(".cargo"))?;
        for path in spec.extra_denied_reads {
            let escaped = Self::escape_sbpl_path(path)?;
            sensitive_reads.push_str(&format!(" (subpath \"{escaped}\")"));
        }

        // agy and dsh run shell commands through a pseudo-terminal. Allow only
        // terminals the sandboxed process allocates itself (the pty extension),
        // never another session's /dev/ttys*.
        let pty = if spec.pty {
            "(allow pseudo-tty)\n\
             (allow file-read* file-write* file-ioctl (literal \"/dev/ptmx\"))\n\
             (allow file-read* file-write* file-ioctl (require-all (regex #\"^/dev/ttys[0-9]+$\") (extension \"com.apple.sandbox.pty\")))\n"
        } else {
            ""
        };
        // The AF_SYSTEM control socket (protocol 2) is what macOS platform
        // network services use; Codex's own network sandbox policy allows
        // exactly this one. It opens no route to a host or port.
        let network_bind_and_inbound = if spec.allow_network {
            "(allow network-bind (local ip \"localhost:*\"))\n\
             (allow network-inbound (local ip \"localhost:*\"))\n\
             (allow system-socket (socket-domain AF_SYSTEM) (socket-protocol 2))\n"
        } else {
            ""
        };
        let network_outbound = if spec.allow_network {
            let loopback = if spec.loopback_rules.is_empty() {
                String::new()
            } else {
                format!(" {}", spec.loopback_rules.join(" "))
            };
            let proxies = if spec.proxy_rules.is_empty() {
                String::new()
            } else {
                format!(" {}", spec.proxy_rules.join(" "))
            };
            format!(
                "\n(allow network-outbound{loopback}{proxies}\n\
                      (remote unix-socket (path-literal \"/private/var/run/mDNSResponder\"))\n\
                      (require-all (remote tcp \"*:80\") (require-not (remote ip \"localhost:*\")))\n\
                      (require-all (remote tcp \"*:443\") (require-not (remote ip \"localhost:*\")))\n\
                      (require-all (remote udp \"*:53\") (require-not (remote ip \"localhost:*\"))))"
            )
        } else {
            String::new()
        };
        let deny_write = match spec.deny_write_subpath {
            Some(path) => format!(
                "\n(deny file-write* (subpath \"{}\"))",
                Self::escape_sbpl_path(path)?
            ),
            None => String::new(),
        };

        Ok(format!(
            "(version 1)\n\
             (deny default)\n\
             (allow process*)\n\
             (allow sysctl-read)\n\
             (allow mach-lookup)\n\
             (deny mach-lookup (global-name \"com.apple.pasteboard.1\"))\n\
             (allow ipc-posix*)\n\
             (allow signal (target same-sandbox))\n\
             (allow file-read*)\n\
             {state_read_rule}\
             {home_read_rule}\
             {own_read_rule}\
             (deny file-read* (literal \"{cargo}/credentials\") (literal \"{cargo}/credentials.toml\"))\n\
             (deny file-read* {sensitive_reads})\n\
             {network_bind_and_inbound}\
             (deny file-read* (regex #\"^/dev/ttys[0-9]+$\"))\n\
             {pty}\
             (allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") {write_roots})\
             {network_outbound}\
             {deny_write}"
        ))
    }

    /// `(literal ...)` rules for `base` and every directory between it and each
    /// allowed path, so those directories can be stat'ed.
    fn ancestor_literals(base: &Path, allowed: &[PathBuf]) -> Result<String, Error> {
        let mut dirs: Vec<PathBuf> = vec![base.to_path_buf()];
        for path in allowed {
            let Ok(rest) = path.strip_prefix(base) else {
                continue;
            };
            let mut current = base.to_path_buf();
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

    #[allow(clippy::too_many_arguments)]
    fn verified_command_for(
        &self,
        vendor: Vendor,
        worker: &Path,
        args: &[OsString],
        roots: &[PathBuf],
        config: Option<&Path>,
        mcp_url: &str,
        first_root_read_only: bool,
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        let port = mcp_url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|url| url.strip_suffix("/mcp"))
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port != 0)
            .ok_or(Error::Invalid)?;
        // A Worker's build directory, when present, is the last root.
        let build = roots
            .first()
            .and_then(|worktree| crate::attempt_build_target(&self.state_dir, worktree));
        let (roots, build) = match roots.split_last() {
            Some((last, rest)) if !first_root_read_only && build.as_ref() == Some(last) => {
                (rest, build)
            }
            _ => (roots, None),
        };
        let mut write_roots = if vendor == Vendor::Claude {
            match roots {
                [worktree, staging] => vec![worktree.clone(), staging.join("polyclave-tmp")],
                [worktree, staging, home] => {
                    let scratch = home.parent().ok_or(Error::Invalid)?;
                    let turn = scratch
                        .file_name()
                        .and_then(|s| s.to_str())
                        .and_then(|s| s.strip_prefix("worker-"))
                        .and_then(|s| s.parse::<i64>().ok())
                        .ok_or(Error::Invalid)?;
                    let name = home
                        .file_name()
                        .and_then(|s| s.to_str())
                        .ok_or(Error::Invalid)?;
                    if Uuid::parse_str(name).is_err()
                        || scratch != crate::tmp_worker_scratch_dir(&self.state_dir, turn)
                        || canonical_real_path(home)? != *home
                        || config.and_then(|p| canonical_or_parent_join(p).ok())
                            != Some(tmp_config_path(&self.state_dir, turn))
                    {
                        return Err(Error::Invalid);
                    }
                    vec![
                        worktree.clone(),
                        staging.join("polyclave-tmp").join(name),
                        home.clone(),
                        claude_project(&self.isolated_home_for(vendor), worktree)?,
                    ]
                }
                _ => return Err(Error::Invalid),
            }
        } else if vendor == Vendor::Mcode {
            let (worktree, staging, scratch, active) = match roots {
                [worktree, staging, scratch] => (worktree, staging, scratch, None),
                [worktree, staging, scratch, active] => (worktree, staging, scratch, Some(active)),
                _ => return Err(Error::Invalid),
            };
            // Pass worktree first so `profile_for_vendor` keeps it read-only
            // for reviewers while allowing writes to `isolated_home`,
            // `staging/polyclave-tmp`, `scratch` and, for the real launcher,
            // its `.mcode-active` directory.
            let mut write = vec![
                worktree.clone(),
                staging.join("polyclave-tmp"),
                scratch.clone(),
            ];
            write.extend(active.cloned());
            write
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
        write_roots.extend(build);
        let dev_ports =
            (!first_root_read_only).then(|| crate::dev_port_range_for_worktree(&roots[0]));
        let mut profile = self.profile_for_vendor(
            vendor,
            &write_roots,
            config,
            Some(port),
            dev_ports,
            first_root_read_only,
        )?;
        // This path is also used by unrelated interactive sessions. Claude's
        // shell gets the private CLAUDE_CODE_TMPDIR instead of a UID-wide grant.
        let uid = std::fs::metadata(&self.state_dir)?.uid();
        profile.push_str(&format!(
            "\n(deny file-read* file-write* (subpath \"/private/tmp/claude-{uid}\"))"
        ));
        let git = Self::escape_sbpl_path(&roots[0].join(".git"))?;
        profile.push_str(&format!("\n(deny file-write* (subpath \"{git}\"))"));
        Ok(self.wrap(worker, args, profile))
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
        let mcode_reviewer = vendor == Vendor::Mcode
            && !args
                .windows(2)
                .any(|w| w[0] == "--permission-policy" && w[1] == "worker");
        self.verified_command_for(vendor, worker, args, roots, config, mcp_url, mcode_reviewer)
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
        self.verified_command_for(vendor, worker, args, roots, config, mcp_url, true)
    }
}

#[cfg(target_os = "macos")]
impl crate::acp::OneShotIsolation for MacosSeatbeltIsolation {
    fn verified_one_shot_command(
        &self,
        vendor: Vendor,
        agent: &Path,
        workdir: &Path,
        home: &Path,
        writable: &[PathBuf],
    ) -> Result<(PathBuf, Vec<OsString>), Error> {
        // The reviewer profile `mcode_acp_reviewer` and the agy path build: the
        // workdir is readable only, and the agent's Hub home, the per-call
        // scratch directory and the mcode launcher's marker directory are the
        // only writable roots. A one-shot has no host MCP server and no staging
        // directory, so no loopback port and no staging tmp are opened.
        let mut roots = Vec::with_capacity(writable.len() + 1);
        roots.push(canonical_or_parent_join(workdir)?);
        for root in writable {
            roots.push(canonical_or_parent_join(root)?);
        }
        let home = canonical_or_parent_join(home)?;
        let profile = self.profile_for_roots(vendor, &home, &roots, None, None, None, true)?;
        Ok(self.wrap(agent, &[], profile))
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

/// Arguments for a read-only Claude Reviewer Run: uses `default` permission mode
/// (never `plan` or `bypassPermissions`), allows inspection, shell checks, and
/// web reads (`Read,Glob,Grep,Bash,WebFetch,WebSearch`), disallows file-editing
/// tools (`Edit,Write,MultiEdit,NotebookEdit`), and pre-approves those allowed
/// tools plus the review-only host MCP reporting tools. Outer Seatbelt keeps
/// the worktree and `.git` read-only.
pub fn claude_reviewer_args(
    config: &Path,
    id: Uuid,
    resume: bool,
    model: Option<&str>,
) -> Vec<OsString> {
    let mut args = [
        "-p",
        "--verbose",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        // Never `plan` (design 637: unreliable, starts the built-in planning
        // flow). In print mode `default` denies every tool not listed in
        // --allowedTools; Seatbelt keeps the worktree and .git read-only.
        "--permission-mode",
        "default",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--tools",
        "Read,Glob,Grep,Bash,WebFetch,WebSearch",
        "--disallowedTools",
        "Edit,Write,MultiEdit,NotebookEdit",
        "--allowedTools",
        "Read,Glob,Grep,Bash,WebFetch,WebSearch,mcp__host__submit_result,mcp__host__report_blocked,mcp__host__report_progress",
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

/// Resolve only the current or historical encoding of the *recorded* cwd.
/// A matching basename in another project's directory is not provenance.
fn project_keys(cwd: &Path) -> Result<Vec<String>, Error> {
    let path = cwd.to_str().ok_or(Error::Invalid)?;
    let current = path
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    let legacy = path.replace(['/', '\\', '.'], "-");
    let mut keys = vec![current];
    if keys[0] != legacy && !legacy.contains(':') {
        keys.push(legacy);
    }
    Ok(keys)
}

fn transcript(
    state: &Path,
    projects: &Path,
    attempt: &polyclave_proto::AttemptDto,
    name: &str,
) -> Result<Option<Dir>, Error> {
    let mut found = None;
    let expected = state
        .join("worktrees")
        .join(format!("{}-a{}", attempt.run_id, attempt.attempt_no));
    if expected != Path::new(&attempt.worktree_path)
        || expected.parent() != Some(state.join("worktrees").as_path())
    {
        return Err(Error::Invalid);
    }
    for key in project_keys(&expected)? {
        let candidate = Dir::source(&projects.join(key)).and_then(|dir| {
            dir.read(name.as_ref(), false)?;
            Ok(dir)
        });
        match candidate {
            Ok(dir) => {
                if found.replace(dir).is_some() {
                    return Err(Error::ResumeIncomplete);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    if let Some(dir) = &found {
        crate::private_copy::bind(state, &format!("claude-project-{}", attempt.id), dir)?;
    }
    Ok(found)
}

/// Resume only from the host-selected preceding Attempt, never from a scan
/// of a writable vendor home. Fresh sessions do not depend on this operation.
pub fn sync_claude_session_for_worktree(
    state: &Path,
    current: &polyclave_proto::AttemptDto,
    previous: Option<&polyclave_proto::AttemptDto>,
) -> Result<(), Error> {
    let thread = current.agent_thread_id.as_deref().ok_or(Error::Invalid)?;
    let name = format!(
        "{}.jsonl",
        Uuid::parse_str(thread).map_err(|_| Error::Invalid)?
    );
    let home = state.join("isolated-homes/claude");
    let projects = home.join("projects");
    let vendor = Dir::private(&home)?;
    crate::private_copy::bind(state, "isolated-homes-claude", &vendor)?;
    let root = Dir::source(&projects)?;
    crate::private_copy::bind(state, "claude-projects", &root)?;
    let target = Path::new(&current.worktree_path);
    if canonical_real_path(target)? != target {
        return Err(Error::ResumeIncomplete);
    }
    if transcript(state, &projects, current, &name)?.is_some() {
        return Ok(());
    }
    let previous = previous
        .filter(|p| {
            p.run_id == current.run_id
                && p.attempt_no.checked_add(1) == Some(current.attempt_no)
                && p.agent_thread_id == current.agent_thread_id
        })
        .ok_or(Error::ResumeIncomplete)?;
    let src = transcript(state, &projects, previous, &name)?.ok_or(Error::ResumeIncomplete)?;
    let dst = projects.join(&project_keys(target)?[0]);
    root.verify()?;
    let dir = Dir::ensure(&dst)?;
    crate::private_copy::bind(state, &format!("claude-project-{}", current.id), &dir)?;
    if crate::private_copy::copy_open(&src, name.as_ref(), &dir, name.as_ref())? == 0 {
        return Err(Error::ResumeIncomplete);
    }
    dir.verify()?;
    root.verify()?;
    vendor.verify()?;
    Ok(())
}

fn claude_project(shared: &Path, worktree: &Path) -> Result<PathBuf, Error> {
    // Match Claude's native cwd key and the host's session migration layout.
    let key: String = worktree
        .to_str()
        .ok_or(Error::Invalid)?
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    Ok(shared.join("projects").join(key))
}

/// A fresh writable config per invocation. Only the current worktree's
/// transcript directory must outlive turn cleanup; skills are read-only in
/// Seatbelt. Never seed from old settings, MCP registrations or login copies.
fn claude_turn_home(
    ctx: &WorkerContext<'_>,
    worktree: &Path,
    call_id: Uuid,
) -> Result<PathBuf, Error> {
    let source = crate::default_vendor_source(Vendor::Claude);
    let shared =
        crate::prepare_isolated_home_from(ctx.state_dir, Vendor::Claude, source.as_deref())?;
    let scratch = crate::prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let home = scratch.join(call_id.to_string());
    create_private_dir(&home)?;
    let project = claude_project(&shared, worktree)?;
    crate::private_dir(&shared.join("projects"))?;
    crate::private_dir(&project)?;
    let local_projects = home.join("projects");
    create_private_dir(&local_projects)?;
    polyclave_os::prepare_isolated_link(
        &project,
        &local_projects.join(project.file_name().ok_or(Error::Invalid)?),
    )?;
    polyclave_os::prepare_isolated_link(&shared.join("skills"), &home.join("skills"))?;

    if let Some(root) = source {
        let login = crate::resolved_root(&root, Vendor::Claude)?.join(".credentials.json");
        if login.try_exists()? {
            if !login.symlink_metadata()?.is_file() {
                return Err(Error::VendorSource(Vendor::Claude));
            }
            #[cfg(unix)]
            if canonical_real_path(&shared.join(".credentials.json"))? != login {
                return Err(Error::VendorSource(Vendor::Claude));
            }
            polyclave_os::prepare_isolated_link(&login, &home.join(".credentials.json"))?;
        }
    }
    Ok(home)
}

pub fn claude_worker(
    ctx: &WorkerContext<'_>,
    new_id: Uuid,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    claude_command(ctx, new_id, isolation, false)
}

/// Builds a confined read-only Claude Reviewer command.
///
/// Restricts Claude's own tools and permission mode via [`claude_reviewer_args`]
/// and wraps the launch with [`WorkerIsolation::verified_reviewer_command_for`]
/// so the worktree and `.git` stay read-only even if Claude ignores its flags.
pub fn claude_reviewer(
    ctx: &WorkerContext<'_>,
    new_id: Uuid,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    claude_command(ctx, new_id, isolation, true)
}

fn claude_command(
    ctx: &WorkerContext<'_>,
    new_id: Uuid,
    isolation: Option<&dyn WorkerIsolation>,
    review_only: bool,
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
    let mut args = if review_only {
        claude_reviewer_args(&config, id, ctx.thread.is_some(), ctx.model)
    } else {
        claude_args(&config, id, ctx.thread.is_some(), ctx.model)
    };
    args.extend(
        ctx.reasoning_effort
            .into_iter()
            .flat_map(claude_effort_args),
    );
    let executable = resolve_cli_binary(ctx.executable)?;
    let call_id = Uuid::new_v4();
    let home = claude_turn_home(ctx, &paths[0], call_id)?;
    let mut env = base_environment();
    apply_staging_temp_env(&paths[1], call_id, &mut env, &["CLAUDE_CODE_TMPDIR"])?;
    if review_only {
        apply_reviewer_build_env(&home, &mut env)?;
    }
    let build = (!review_only)
        .then(|| crate::prepared_build_target(ctx.state_dir, &paths[0]))
        .flatten();
    crate::apply_worker_build_env(build.as_deref(), &mut env);
    let mut isolation_roots = vec![paths[0].clone(), paths[1].clone(), home.clone()];
    isolation_roots.extend(build);
    let (executable, args) = if review_only {
        isolation.verified_reviewer_command_for(
            Vendor::Claude,
            &executable,
            &args,
            &isolation_roots,
            Some(&config),
            ctx.mcp_url,
        )?
    } else {
        isolation.verified_worker_command_for(
            Vendor::Claude,
            &executable,
            &args,
            &isolation_roots,
            Some(&config),
            ctx.mcp_url,
        )?
    };
    if !review_only {
        crate::apply_dev_ports_env(&paths[0], &mut env);
    }
    env.push(("CLAUDE_CONFIG_DIR".into(), home.into_os_string()));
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
