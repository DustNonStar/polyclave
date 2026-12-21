use super::{
    is_strict_lower_sha1, validate_short_lead_branch_syntax, DeliveryPreview, Hub, RemoveDirOnDrop,
};
use polyclave_store::ControlMode;
use serde::Serialize;
use std::{
    collections::BTreeSet,
    io,
    path::{Path as FsPath, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    time::{Duration, Instant},
};

pub(super) const BUNDLED_PRIVACY_SCAN_PY: &[u8] =
    include_bytes!("../../../../scripts/privacy_scan.py");
const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_SCAN_OUTPUT_BYTES: u64 = 256 * 1024;
const ALLOWED_FINDING_RULES: [&str; 5] = [
    "private path or secret",
    "email address",
    "non-noreply author or committer",
    "prohibited path",
    "file over 400 KB",
];

const CANCEL_REASON_NONE: u8 = 0;
const CANCEL_REASON_CANCELLED: u8 = 1;
const CANCEL_REASON_TIMEOUT: u8 = 2;
const CANCEL_REASON_OUTPUT_LIMIT: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryPrivacyStatus {
    Clean,
    Findings,
    Incomplete,
    Stale,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryPrivacyReport {
    pub status: DeliveryPrivacyStatus,
    pub passed: bool,
    pub publish_authorized: bool,
    pub ticket_id: String,
    pub source_branch: String,
    pub source_ref: String,
    pub source_sha: String,
    pub target_branch: String,
    pub target_ref: String,
    pub target_sha: String,
    pub range: String,
    pub commit_count: usize,
    pub control_mode: Option<ControlMode>,
    pub control_epoch: i64,
    pub scanner_version: String,
    pub finding_count: usize,
    pub finding_rules: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

#[derive(Debug)]
pub enum DeliveryPrivacyError {
    Invalid(&'static str),
    NotFound,
    Stale {
        report: Box<DeliveryPrivacyReport>,
        message: &'static str,
    },
    Internal,
}

#[derive(Clone, Copy)]
pub(super) struct ScanRuntime<'a> {
    pub(super) timeout: Duration,
    pub(super) max_output_bytes: u64,
    pub(super) scanner_bytes: &'a [u8],
    pub(super) python_program: Option<&'a FsPath>,
    pub(super) git_program: Option<&'a FsPath>,
}

impl Default for ScanRuntime<'static> {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_SCAN_TIMEOUT,
            max_output_bytes: MAX_SCAN_OUTPUT_BYTES,
            scanner_bytes: BUNDLED_PRIVACY_SCAN_PY,
            python_program: None,
            git_program: None,
        }
    }
}

struct VerifiedBinding {
    repo_cwd: PathBuf,
    preview: DeliveryPreview,
}

pub(super) enum ScanOutcome {
    Clean,
    Findings {
        finding_count: usize,
        finding_rules: Vec<&'static str>,
    },
    Incomplete(&'static str),
}

struct ScanBinding<'a> {
    ticket_id: &'a str,
    lead_branch: &'a str,
    expected_sha: &'a str,
    expected_base_sha: &'a str,
    expected_epoch: i64,
}

impl<'a> ScanBinding<'a> {
    fn base_report(
        &self,
        status: DeliveryPrivacyStatus,
        scanner_version: String,
        control_mode: Option<ControlMode>,
        commit_count: usize,
        reason: Option<&'static str>,
    ) -> DeliveryPrivacyReport {
        DeliveryPrivacyReport {
            status,
            passed: matches!(status, DeliveryPrivacyStatus::Clean),
            publish_authorized: false,
            ticket_id: self.ticket_id.to_owned(),
            source_branch: self.lead_branch.to_owned(),
            source_ref: format!("refs/heads/{}", self.lead_branch),
            source_sha: self.expected_sha.to_owned(),
            target_branch: "main".to_owned(),
            target_ref: "refs/heads/main".to_owned(),
            target_sha: self.expected_base_sha.to_owned(),
            range: format!("{}..{}", self.expected_base_sha, self.expected_sha),
            commit_count,
            control_mode,
            control_epoch: self.expected_epoch,
            scanner_version,
            finding_count: 0,
            finding_rules: Vec::new(),
            reason,
        }
    }

    fn stale(
        &self,
        scanner_version: String,
        control_mode: Option<ControlMode>,
        commit_count: usize,
        reason: &'static str,
        message: &'static str,
    ) -> DeliveryPrivacyError {
        DeliveryPrivacyError::Stale {
            report: Box::new(self.base_report(
                DeliveryPrivacyStatus::Stale,
                scanner_version,
                control_mode,
                commit_count,
                Some(reason),
            )),
            message,
        }
    }
}

pub(super) fn scanner_version_for(bytes: &[u8]) -> String {
    format!("privacy-scan-py:sha256:{}", sha256_hex(bytes))
}

#[cfg(test)]
pub(super) fn bundled_scanner_version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| scanner_version_for(BUNDLED_PRIVACY_SCAN_PY))
        .as_str()
}

pub(super) fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            *slot = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, val) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(val);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

fn validate_inputs(binding: &ScanBinding<'_>) -> Result<(), &'static str> {
    if binding.ticket_id.is_empty() || binding.ticket_id != binding.ticket_id.trim() {
        return Err("ticket_id must be non-empty without surrounding whitespace");
    }
    validate_short_lead_branch_syntax(binding.lead_branch)?;
    if !is_strict_lower_sha1(binding.expected_sha) {
        return Err("expected_sha must be a 40-character lowercase hex commit SHA");
    }
    if !is_strict_lower_sha1(binding.expected_base_sha) {
        return Err("expected_base_sha must be a 40-character lowercase hex commit SHA");
    }
    if binding.expected_epoch <= 0 {
        return Err("expected_epoch must be a positive integer");
    }
    Ok(())
}

fn classify_preview_refusal(detail: &str) -> (&'static str, &'static str) {
    if detail.contains("is not active") {
        ("ticket_inactive", "ticket is not active")
    } else if detail.contains("external_hub") {
        (
            "control_mode_changed",
            "delivery privacy scan requires external_hub control mode",
        )
    } else if detail.contains("main baseline") {
        (
            "baseline_not_main",
            "delivery privacy scan requires main baseline",
        )
    } else if detail.contains("lead branch ") && detail.contains(" points to ") {
        ("head_sha_mismatch", "candidate head commit does not match")
    } else if detail.contains("no commits ahead") {
        ("empty_range", "candidate range is empty")
    } else if detail.contains("symbolic")
        || detail.contains("symlink")
        || detail.contains("does not exist")
        || detail.contains("commit object")
        || detail.contains("ambiguously")
        || detail.contains("resolved unexpectedly")
        || detail.contains("exact local commit")
    {
        ("invalid_ref", "candidate or baseline ref is invalid")
    } else if detail.contains("repository") {
        ("repo_unavailable", "ticket repository is unavailable")
    } else {
        ("range_unverified", "candidate range could not be verified")
    }
}

fn is_lower_hex_12(s: &str) -> bool {
    s.len() == 12
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_finding_location(location: &str) -> bool {
    if let Some((commit, blob)) = location.split_once(':') {
        is_lower_hex_12(commit) && is_lower_hex_12(blob)
    } else {
        is_lower_hex_12(location)
    }
}

fn strip_one_line_ending(bytes: &[u8]) -> &[u8] {
    let without_lf = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if cfg!(windows) {
        without_lf.strip_suffix(b"\r").unwrap_or(without_lf)
    } else {
        without_lf
    }
}

pub(super) fn classify_scan_output(
    exit_code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
    base_sha: &str,
    head_sha: &str,
) -> ScanOutcome {
    match exit_code {
        Some(0) => {
            let expected_lf = format!(
                "privacy-scan: clean ({}..{})\n",
                &base_sha[..12],
                &head_sha[..12]
            );
            let exact_stdout = stdout == expected_lf.as_bytes()
                || (cfg!(windows) && stdout == expected_lf.replace('\n', "\r\n").as_bytes());
            if stderr.is_empty() && exact_stdout {
                ScanOutcome::Clean
            } else {
                ScanOutcome::Incomplete("unexpected_output")
            }
        }
        Some(1) => {
            if !stdout.is_empty() {
                return ScanOutcome::Incomplete("unexpected_output");
            }
            let Ok(text) = std::str::from_utf8(stderr) else {
                return ScanOutcome::Incomplete("unexpected_output");
            };
            let Some(body) = text.strip_suffix('\n') else {
                return ScanOutcome::Incomplete("unexpected_output");
            };
            let mut rules = BTreeSet::new();
            let mut finding_count = 0usize;
            for raw_line in body.split('\n') {
                let line = if cfg!(windows) {
                    raw_line.strip_suffix('\r').unwrap_or(raw_line)
                } else {
                    raw_line
                };
                if line.is_empty() {
                    return ScanOutcome::Incomplete("unexpected_output");
                }
                let Some(rest) = line.strip_prefix("privacy-scan: ") else {
                    return ScanOutcome::Incomplete("unexpected_output");
                };
                let Some((location, rule)) = rest.split_once(": ") else {
                    return ScanOutcome::Incomplete("unexpected_output");
                };
                if !valid_finding_location(location) {
                    return ScanOutcome::Incomplete("unexpected_output");
                }
                let Some(&static_rule) = ALLOWED_FINDING_RULES.iter().find(|&&r| r == rule) else {
                    return ScanOutcome::Incomplete("unexpected_output");
                };
                rules.insert(static_rule);
                finding_count += 1;
            }
            if finding_count == 0 {
                return ScanOutcome::Incomplete("unexpected_output");
            }
            ScanOutcome::Findings {
                finding_count,
                finding_rules: rules.into_iter().collect(),
            }
        }
        Some(2) => {
            if stdout.is_empty()
                && strip_one_line_ending(stderr)
                    == b"privacy-scan: incomplete: full Git history required"
            {
                ScanOutcome::Incomplete("shallow_repository")
            } else {
                ScanOutcome::Incomplete("incomplete_scan")
            }
        }
        _ => ScanOutcome::Incomplete("scanner_error"),
    }
}

fn is_valid_trusted_binary(candidate: &FsPath, repo_cwd: &FsPath) -> Option<PathBuf> {
    let canonical = polyclave_os::canonical_real_path(candidate).ok()?;
    let meta = std::fs::metadata(&canonical).ok()?;
    if !meta.is_file() || canonical.starts_with(repo_cwd) {
        return None;
    }
    Some(canonical)
}

fn resolve_trusted_binary(
    name: &str,
    repo_cwd: &FsPath,
    override_path: Option<&FsPath>,
) -> Result<PathBuf, &'static str> {
    if let Some(path) = override_path {
        return is_valid_trusted_binary(path, repo_cwd).ok_or("runtime_unavailable");
    }
    #[cfg(unix)]
    {
        for dir in ["/usr/bin", "/bin", "/opt/homebrew/bin", "/usr/local/bin"] {
            let candidate = FsPath::new(dir).join(name);
            if let Some(valid) = is_valid_trusted_binary(&candidate, repo_cwd) {
                return Ok(valid);
            }
        }
    }
    let resolved =
        polyclave_os::resolve_cli_binary(FsPath::new(name)).map_err(|_| "runtime_unavailable")?;
    is_valid_trusted_binary(&resolved, repo_cwd).ok_or("runtime_unavailable")
}

fn resolve_python_binary(
    repo_cwd: &FsPath,
    override_path: Option<&FsPath>,
) -> Result<PathBuf, &'static str> {
    if override_path.is_some() {
        return resolve_trusted_binary("python3", repo_cwd, override_path);
    }
    match resolve_trusted_binary("python3", repo_cwd, None) {
        Ok(py) => Ok(py),
        #[cfg(windows)]
        Err(_) => resolve_trusted_binary("python", repo_cwd, None),
        #[cfg(not(windows))]
        Err(err) => Err(err),
    }
}

fn configure_sanitized_env(cmd: &mut Command, git_dir: &FsPath) {
    cmd.env_clear();
    // polyclave_os::CommandTree on Windows rebuilds from std::env::vars_os()
    // and only honors explicit removals, so clear every inherited key as well.
    for (key, _) in std::env::vars_os() {
        cmd.env_remove(key);
    }
    #[cfg(windows)]
    {
        for key in ["SYSTEMROOT", "WINDIR", "PATHEXT"] {
            if let Some(val) = std::env::var_os(key) {
                cmd.env(key, val);
            }
        }
        cmd.env("NoDefaultCurrentDirectoryInExePath", "1");
    }
    cmd.env("PATH", git_dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .env("GIT_CONFIG_COUNT", "5")
        .env("GIT_CONFIG_KEY_0", "core.fsmonitor")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_CONFIG_KEY_1", "core.hooksPath")
        .env("GIT_CONFIG_VALUE_1", "")
        .env("GIT_CONFIG_KEY_2", "credential.helper")
        .env("GIT_CONFIG_VALUE_2", "")
        .env("GIT_CONFIG_KEY_3", "core.pager")
        .env("GIT_CONFIG_VALUE_3", "cat")
        .env("GIT_CONFIG_KEY_4", "core.sshCommand")
        .env("GIT_CONFIG_VALUE_4", "false")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("PYTHONDONTWRITEBYTECODE", "1");
}

fn file_exceeds_limit(path: &FsPath, max_bytes: u64) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.len() > max_bytes)
        .unwrap_or(false)
}

pub(super) fn execute_isolated_scan(
    state_dir: &FsPath,
    repo_cwd: &FsPath,
    base_sha: &str,
    head_sha: &str,
    shutdown: &AtomicBool,
    runtime: ScanRuntime<'_>,
) -> ScanOutcome {
    let git_exe = match resolve_trusted_binary("git", repo_cwd, runtime.git_program) {
        Ok(path) => path,
        Err(reason) => return ScanOutcome::Incomplete(reason),
    };
    let Some(git_dir) = git_exe.parent() else {
        return ScanOutcome::Incomplete("runtime_unavailable");
    };
    let python_exe = match resolve_python_binary(repo_cwd, runtime.python_program) {
        Ok(path) => path,
        Err(reason) => return ScanOutcome::Incomplete(reason),
    };

    let tmp_root = state_dir.join("tmp");
    if std::fs::create_dir_all(&tmp_root).is_err() {
        return ScanOutcome::Incomplete("scratch_dir_unavailable");
    }
    let scratch_dir = tmp_root.join(format!("delivery-privacy-{}", uuid::Uuid::new_v4()));
    if polyclave_os::create_private_dir(&scratch_dir).is_err() {
        return ScanOutcome::Incomplete("scratch_dir_unavailable");
    }
    let _scratch_guard = RemoveDirOnDrop(scratch_dir.clone());

    let script_path = scratch_dir.join("privacy_scan.py");
    if polyclave_os::write_private_file(&script_path, runtime.scanner_bytes).is_err() {
        return ScanOutcome::Incomplete("scratch_dir_unavailable");
    }

    let mut cmd = Command::new(&python_exe);
    cmd.args(["-I", "-S", "-B"])
        .arg(&script_path)
        .arg(base_sha)
        .arg(head_sha)
        .current_dir(repo_cwd);
    configure_sanitized_env(&mut cmd, git_dir);

    let deadline = Instant::now() + runtime.timeout;
    let stdout_path = scratch_dir.join("command.stdout");
    let stderr_path = scratch_dir.join("command.stderr");
    let abort_reason = AtomicU8::new(CANCEL_REASON_NONE);
    let max_output_bytes = runtime.max_output_bytes;

    let output = polyclave_os::cancellable_output(cmd, &scratch_dir, || {
        if shutdown.load(Ordering::Acquire) {
            abort_reason.store(CANCEL_REASON_CANCELLED, Ordering::Release);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "scan cancelled"));
        }
        if Instant::now() >= deadline {
            abort_reason.store(CANCEL_REASON_TIMEOUT, Ordering::Release);
            return Err(io::Error::new(io::ErrorKind::TimedOut, "scan timed out"));
        }
        if file_exceeds_limit(&stdout_path, max_output_bytes)
            || file_exceeds_limit(&stderr_path, max_output_bytes)
        {
            abort_reason.store(CANCEL_REASON_OUTPUT_LIMIT, Ordering::Release);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "scan output exceeded limit",
            ));
        }
        Ok(())
    });

    let output = match output {
        Ok(out) => out,
        Err(err) => {
            return match abort_reason.load(Ordering::Acquire) {
                CANCEL_REASON_CANCELLED => ScanOutcome::Incomplete("scanner_cancelled"),
                CANCEL_REASON_TIMEOUT => ScanOutcome::Incomplete("scanner_timeout"),
                CANCEL_REASON_OUTPUT_LIMIT => ScanOutcome::Incomplete("output_limit_exceeded"),
                _ if err.to_string().contains("unconfirmed") => {
                    ScanOutcome::Incomplete("scanner_stop_unconfirmed")
                }
                _ => ScanOutcome::Incomplete("scanner_error"),
            };
        }
    };

    if (output.stdout.len() as u64) > max_output_bytes
        || (output.stderr.len() as u64) > max_output_bytes
    {
        return ScanOutcome::Incomplete("output_limit_exceeded");
    }

    classify_scan_output(
        output.status.code(),
        &output.stdout,
        &output.stderr,
        base_sha,
        head_sha,
    )
}

impl Hub {
    pub fn check_delivery_privacy(
        &self,
        ticket_id: &str,
        lead_branch: &str,
        expected_sha: &str,
        expected_base_sha: &str,
        expected_epoch: i64,
    ) -> Result<DeliveryPrivacyReport, DeliveryPrivacyError> {
        self.check_delivery_privacy_with_runtime(
            ticket_id,
            lead_branch,
            expected_sha,
            expected_base_sha,
            expected_epoch,
            ScanRuntime::default(),
            || {},
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_delivery_privacy_with_runtime(
        &self,
        ticket_id: &str,
        lead_branch: &str,
        expected_sha: &str,
        expected_base_sha: &str,
        expected_epoch: i64,
        runtime: ScanRuntime<'_>,
        after_scan: impl FnOnce(),
    ) -> Result<DeliveryPrivacyReport, DeliveryPrivacyError> {
        let binding = ScanBinding {
            ticket_id,
            lead_branch,
            expected_sha,
            expected_base_sha,
            expected_epoch,
        };
        if let Err(msg) = validate_inputs(&binding) {
            return Err(DeliveryPrivacyError::Invalid(msg));
        }
        let scanner_version = scanner_version_for(runtime.scanner_bytes);
        let before = self.verify_delivery_privacy_binding(&binding, &scanner_version, false)?;
        let outcome = execute_isolated_scan(
            &self.state,
            &before.repo_cwd,
            binding.expected_base_sha,
            binding.expected_sha,
            &self.lifecycle.shutdown.flag,
            runtime,
        );
        after_scan();
        let after = self.verify_delivery_privacy_binding(&binding, &scanner_version, true)?;
        if after.repo_cwd != before.repo_cwd
            || after.preview.commit_shas != before.preview.commit_shas
            || after.preview.range != before.preview.range
            || after.preview.source_sha != before.preview.source_sha
            || after.preview.target_sha != before.preview.target_sha
            || after.preview.control_mode != before.preview.control_mode
            || after.preview.control_epoch != before.preview.control_epoch
            || after.preview.ticket_status != before.preview.ticket_status
        {
            return Err(binding.stale(
                scanner_version,
                Some(after.preview.control_mode),
                after.preview.commit_count,
                "preview_changed",
                "candidate preview changed during privacy scan",
            ));
        }

        let mut report = match outcome {
            ScanOutcome::Clean => binding.base_report(
                DeliveryPrivacyStatus::Clean,
                scanner_version,
                Some(after.preview.control_mode),
                after.preview.commit_count,
                None,
            ),
            ScanOutcome::Findings {
                finding_count,
                finding_rules,
            } => {
                let mut report = binding.base_report(
                    DeliveryPrivacyStatus::Findings,
                    scanner_version,
                    Some(after.preview.control_mode),
                    after.preview.commit_count,
                    Some("privacy_findings"),
                );
                report.finding_count = finding_count;
                report.finding_rules = finding_rules;
                report
            }
            ScanOutcome::Incomplete(reason) => binding.base_report(
                DeliveryPrivacyStatus::Incomplete,
                scanner_version,
                Some(after.preview.control_mode),
                after.preview.commit_count,
                Some(reason),
            ),
        };
        report.publish_authorized = false;
        Ok(report)
    }

    fn verify_delivery_privacy_binding(
        &self,
        binding: &ScanBinding<'_>,
        scanner_version: &str,
        post_scan: bool,
    ) -> Result<VerifiedBinding, DeliveryPrivacyError> {
        let preview = match self.preview_delivery(
            binding.ticket_id,
            binding.lead_branch,
            binding.expected_sha,
        ) {
            Ok(preview) => preview,
            Err(polyclave_store::Error::NotFound) if !post_scan => {
                return Err(DeliveryPrivacyError::NotFound);
            }
            Err(polyclave_store::Error::NotFound) => {
                return Err(binding.stale(
                    scanner_version.to_owned(),
                    None,
                    0,
                    "ticket_missing",
                    "ticket is no longer available",
                ));
            }
            Err(polyclave_store::Error::Invalid(msg)) => {
                return Err(DeliveryPrivacyError::Invalid(msg));
            }
            Err(polyclave_store::Error::Refused(detail)) => {
                let (reason, message) = classify_preview_refusal(&detail);
                return Err(binding.stale(scanner_version.to_owned(), None, 0, reason, message));
            }
            Err(_) => {
                return Err(binding.stale(
                    scanner_version.to_owned(),
                    None,
                    0,
                    "state_unavailable",
                    "delivery binding state could not be verified",
                ));
            }
        };

        let paused = self
            .store
            .pause_state()
            .map(|state| state.paused)
            .map_err(|_| DeliveryPrivacyError::Internal)?;
        if paused || preview.missing_gates.iter().any(|g| g == "daemon_paused") {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "daemon_paused",
                "daemon is paused",
            ));
        }
        if preview.ticket_id != binding.ticket_id || preview.ticket_status != "active" {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "ticket_inactive",
                "ticket is not active",
            ));
        }
        if preview.control_mode != ControlMode::ExternalHub {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "control_mode_changed",
                "delivery privacy scan requires external_hub control mode",
            ));
        }
        if preview.control_epoch != binding.expected_epoch {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "control_epoch_changed",
                "project control epoch does not match expected_epoch",
            ));
        }
        if preview.target_branch != "main"
            || preview.target_ref != "refs/heads/main"
            || preview.target_sha != binding.expected_base_sha
        {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "base_sha_mismatch",
                "baseline main commit does not match expected_base_sha",
            ));
        }
        if preview.source_branch != binding.lead_branch
            || preview.source_ref != format!("refs/heads/{}", binding.lead_branch)
            || preview.source_sha != binding.expected_sha
        {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "head_sha_mismatch",
                "candidate head commit does not match expected_sha",
            ));
        }
        if preview.range != format!("{}..{}", binding.expected_base_sha, binding.expected_sha) {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "preview_changed",
                "candidate range does not match expected commits",
            ));
        }

        let (ticket, _mandate) =
            self.store
                .hub_ticket_mandate(binding.ticket_id)
                .map_err(|_| {
                    binding.stale(
                        scanner_version.to_owned(),
                        Some(preview.control_mode),
                        preview.commit_count,
                        "ticket_missing",
                        "ticket is no longer available",
                    )
                })?;
        let repo_cwd =
            polyclave_os::canonical_real_path(FsPath::new(&ticket.repo)).map_err(|_| {
                binding.stale(
                    scanner_version.to_owned(),
                    Some(preview.control_mode),
                    preview.commit_count,
                    "repo_unavailable",
                    "ticket repository is unavailable",
                )
            })?;
        if !repo_cwd.is_dir() {
            return Err(binding.stale(
                scanner_version.to_owned(),
                Some(preview.control_mode),
                preview.commit_count,
                "repo_unavailable",
                "ticket repository is unavailable",
            ));
        }

        Ok(VerifiedBinding { repo_cwd, preview })
    }
}
