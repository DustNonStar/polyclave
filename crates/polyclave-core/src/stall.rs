//! Worker turn stall detection and targeted stuck-command termination.
//!
//! A Worker turn is considered stuck only when all four conditions hold
//! continuously for longer than the configured limit (default 10 minutes):
//! 1. no new agent event or output from the CLI;
//! 2. no file change in the Attempt's worktree outside `target/`;
//! 3. processes that appeared after the turn's baseline use almost no CPU
//!    (summed CPU growth stays below [`STALL_CPU_GROWTH_THRESHOLD`]);
//! 4. none of those processes is waiting on a host-visible network connection
//!    or a Polyclave lock.
//!
//! When triggered, the host ends ONLY the deepest process of the newest
//! descendant chain created after the baseline — never the CLI, supervisor,
//! ACP bridge, or Run.

use crate::mirror::MirrorManager;
use polyclave_adapters::output::redact_complete;
use polyclave_os::{ProcessIdentity, ProcessSample, TurnScopeProbe};
use polyclave_store::{now, Error, Store};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, UNIX_EPOCH},
};

/// Default stall limit in minutes (Decision S7-C08 revision).
pub use polyclave_store::{DEFAULT_STALL_LIMIT_MINUTES, STUCK_COMMAND_EVENT_KIND};

/// Default continuous duration all four stall conditions must hold before acting.
pub const DEFAULT_STALL_LIMIT: Duration = Duration::from_secs(DEFAULT_STALL_LIMIT_MINUTES * 60);

/// Maximum summed CPU growth over the stall window that still counts as
/// "almost no CPU". Growth at or above this threshold resets the stall window.
pub const STALL_CPU_GROWTH_THRESHOLD: Duration = Duration::from_millis(50);

/// Default polling interval while checking the four stall conditions.
pub const DEFAULT_STALL_POLL_INTERVAL: Duration = Duration::from_secs(5);

/// Runtime configuration for Worker turn stall watching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StallWatchConfig {
    /// How long all four conditions must hold continuously before acting.
    pub limit: Duration,
    /// Minimum summed CPU growth over the window that counts as active work.
    pub cpu_threshold: Duration,
    /// How often the watcher polls process and worktree state while quiet.
    pub poll_interval: Duration,
    /// When `false` (host setting `0` minutes), record the turn event and notify
    /// the lead without terminating the stuck process.
    pub auto_stop: bool,
}

impl Default for StallWatchConfig {
    fn default() -> Self {
        Self {
            limit: DEFAULT_STALL_LIMIT,
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: DEFAULT_STALL_POLL_INTERVAL,
            auto_stop: true,
        }
    }
}

impl StallWatchConfig {
    /// Builds a [`StallWatchConfig`] from the host setting in minutes.
    /// `0` disables automatic process termination while keeping observation
    /// records and lead notifications at [`DEFAULT_STALL_LIMIT`].
    pub fn from_limit_minutes(minutes: u64) -> Self {
        if minutes == 0 {
            Self {
                limit: DEFAULT_STALL_LIMIT,
                auto_stop: false,
                ..Self::default()
            }
        } else {
            Self {
                limit: Duration::from_secs(minutes.saturating_mul(60)),
                auto_stop: true,
                ..Self::default()
            }
        }
    }
}

/// Persisted payload for a `stuck_command` turn event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StuckCommandRecord {
    pub run_id: String,
    pub turn_id: i64,
    pub command_line: String,
    pub pid: u32,
    pub duration_stuck_secs: u64,
    pub ended: bool,
}

/// A post-baseline process sample paired with its OS start-time sort key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateProcess {
    pub sample: ProcessSample,
    pub started_at: Option<u64>,
}

/// Outcome returned when [`StallWatcher::poll`] detects and handles a stuck command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StallAction {
    pub target: ProcessSample,
    pub duration_stuck: Duration,
    pub ended: bool,
}

/// Per-candidate network safety classification for Condition 4.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NetworkState {
    /// Confirmed no active or listening IPv4/IPv6 socket (or platform without
    /// socket inspection, preserving existing behavior).
    #[default]
    Clear,
    /// Holds a listening IPv4/IPv6 TCP socket (e.g. an idle dev server).
    /// Excluded from stop targets along with its post-baseline ancestors,
    /// without exempting unrelated stuck siblings.
    Listening,
    /// Holds active IPv4/IPv6 network traffic (blocks stall action across the turn).
    Active,
    /// Socket inspection failed, timed out, was denied, truncated, or exceeded
    /// bounds. Must never justify signalling a target.
    Unknown,
}

/// Outcome of inspecting Condition 4 (Polyclave lock and candidate network state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetworkInspection {
    /// A Polyclave reference lock is held or at least one candidate has active
    /// IPv4/IPv6 network traffic; the whole turn is considered waiting.
    Blocked,
    /// No lock or active network traffic was observed; entries correspond 1:1
    /// with the candidates slice passed to [`StallProbe::inspect_network_or_lock`].
    Checked(Vec<NetworkState>),
}

/// Sampling and stop interface for [`StallWatcher`], abstracting OS calls for tests.
pub trait StallProbe {
    fn capture_baseline(&self);
    fn has_baseline(&self) -> bool;
    fn sample_post_baseline(&self) -> Vec<CandidateProcess>;
    fn worktree_fingerprint(&self) -> u64;
    fn is_waiting_on_network_or_lock(&self, candidates: &[CandidateProcess]) -> bool;
    /// Bounded Condition 4 inspection across all `candidates` for a single poll.
    ///
    /// Default delegates to [`Self::is_waiting_on_network_or_lock`] and marks
    /// every candidate [`NetworkState::Clear`] when not blocked.
    fn inspect_network_or_lock(&self, candidates: &[CandidateProcess]) -> NetworkInspection {
        if self.is_waiting_on_network_or_lock(candidates) {
            NetworkInspection::Blocked
        } else {
            NetworkInspection::Checked(vec![NetworkState::Clear; candidates.len()])
        }
    }
    fn process_identity(&self, pid: u32) -> Option<ProcessIdentity>;
    fn stop_single_process(&self, identity: &ProcessIdentity) -> std::io::Result<bool>;
}

/// Production [`StallProbe`] backed by the shared [`TurnScopeProbe`], worktree
/// metadata hashing, OS network-socket inspection, and repository reference lock.
pub struct OsStallProbe {
    scope: Arc<TurnScopeProbe>,
    worktree: PathBuf,
    repo: PathBuf,
}

impl OsStallProbe {
    pub fn new(
        marker: Option<String>,
        root_pid: Option<u32>,
        worktree: PathBuf,
        repo: PathBuf,
    ) -> Self {
        Self {
            scope: Arc::new(TurnScopeProbe::new(marker, root_pid)),
            worktree,
            repo,
        }
    }

    pub fn scope(&self) -> Arc<TurnScopeProbe> {
        self.scope.clone()
    }

    fn reference_lock_held(&self) -> bool {
        MirrorManager::reference_lock(&self.repo)
            .ok()
            .is_some_and(|lock| lock.try_lock().is_err())
    }
}

#[cfg(any(target_os = "macos", test))]
fn inspect_candidates_until<F, N>(
    candidates: &[CandidateProcess],
    deadline: Instant,
    mut now: N,
    mut inspect_pid: F,
) -> NetworkInspection
where
    F: FnMut(u32, Instant) -> NetworkState,
    N: FnMut() -> Instant,
{
    let mut states = Vec::with_capacity(candidates.len());
    for c in candidates {
        if now() >= deadline {
            // Remaining candidates cannot be inspected within the shared poll
            // budget; mark them Unknown so they are never falsely signalled.
            states.resize(candidates.len(), NetworkState::Unknown);
            return NetworkInspection::Checked(states);
        }
        match inspect_pid(c.sample.pid, deadline) {
            NetworkState::Active => return NetworkInspection::Blocked,
            state => states.push(state),
        }
    }
    NetworkInspection::Checked(states)
}

impl StallProbe for OsStallProbe {
    fn capture_baseline(&self) {
        self.scope.capture_baseline();
    }

    fn has_baseline(&self) -> bool {
        self.scope.has_baseline()
    }

    fn sample_post_baseline(&self) -> Vec<CandidateProcess> {
        self.scope
            .sample()
            .into_iter()
            .map(|sample| {
                let started_at = polyclave_os::process_start_key(sample.pid);
                CandidateProcess { sample, started_at }
            })
            .collect()
    }

    fn worktree_fingerprint(&self) -> u64 {
        worktree_fingerprint(&self.worktree)
    }

    fn is_waiting_on_network_or_lock(&self, candidates: &[CandidateProcess]) -> bool {
        matches!(
            self.inspect_network_or_lock(candidates),
            NetworkInspection::Blocked
        )
    }

    fn inspect_network_or_lock(&self, candidates: &[CandidateProcess]) -> NetworkInspection {
        if self.reference_lock_held() {
            return NetworkInspection::Blocked;
        }
        #[cfg(target_os = "macos")]
        {
            let deadline = Instant::now() + polyclave_os::DEFAULT_SOCKET_INSPECT_TIMEOUT;
            inspect_candidates_until(candidates, deadline, Instant::now, |pid, dl| {
                match polyclave_os::inspect_network_sockets_until(pid, dl) {
                    polyclave_os::NetworkSocketStatus::NoRelevantSocket => NetworkState::Clear,
                    polyclave_os::NetworkSocketStatus::ListeningTcp => NetworkState::Listening,
                    polyclave_os::NetworkSocketStatus::ActiveTraffic => NetworkState::Active,
                    polyclave_os::NetworkSocketStatus::Inconclusive => NetworkState::Unknown,
                }
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            if candidates
                .iter()
                .any(|c| polyclave_os::has_active_network_connection(c.sample.pid))
            {
                NetworkInspection::Blocked
            } else {
                NetworkInspection::Checked(vec![NetworkState::Clear; candidates.len()])
            }
        }
    }

    fn process_identity(&self, pid: u32) -> Option<ProcessIdentity> {
        polyclave_os::process_identity(pid).ok().flatten()
    }

    fn stop_single_process(&self, identity: &ProcessIdentity) -> std::io::Result<bool> {
        if self.scope.root_pid() == Some(identity.pid) || self.scope.is_in_baseline(identity.pid) {
            return Ok(false);
        }
        polyclave_os::stop_single_process(identity, self.scope.marker())
    }
}

struct StallWindow {
    started_at: Instant,
    start_cpu: Duration,
    pids: HashSet<u32>,
    target: (u32, Option<u64>),
}

/// Four-condition continuous stall watcher for a single Worker turn.
pub struct StallWatcher<P> {
    config: StallWatchConfig,
    probe: P,
    last_poll_at: Option<Instant>,
    last_fingerprint: Option<u64>,
    window: Option<StallWindow>,
    acted: HashSet<(u32, String)>,
}

impl<P: StallProbe> StallWatcher<P> {
    pub fn new(config: StallWatchConfig, probe: P) -> Self {
        Self {
            config,
            probe,
            last_poll_at: None,
            last_fingerprint: None,
            window: None,
            acted: HashSet::new(),
        }
    }

    /// Record any new agent event or raw stdout/stderr output from the CLI.
    /// The first call freezes the turn's process baseline; every call resets
    /// the continuous stall window (Condition 1).
    pub fn on_output(&mut self, now: Instant) {
        if !self.probe.has_baseline() {
            self.probe.capture_baseline();
        }
        self.window = None;
        self.last_poll_at = Some(now);
    }

    /// Evaluate the four stall conditions when `poll_interval` has elapsed.
    pub fn poll(&mut self, now: Instant) -> Option<StallAction> {
        if !self.probe.has_baseline() {
            return None;
        }
        if self
            .last_poll_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < self.config.poll_interval)
        {
            return None;
        }
        self.last_poll_at = Some(now);

        let candidates = self.probe.sample_post_baseline();
        if candidates.is_empty() {
            // Silence alone never ends anything; no post-baseline command is running.
            self.window = None;
            return None;
        }

        // Condition 2: no file change in the Attempt's worktree outside `target/`.
        let fp = self.probe.worktree_fingerprint();
        if self.last_fingerprint.is_some_and(|prev| prev != fp) {
            self.last_fingerprint = Some(fp);
            self.window = None;
            return None;
        }
        self.last_fingerprint = Some(fp);

        // Condition 4: none of the post-baseline processes waits on network or a
        // Polyclave lock, and inspection did not fail or come back inconclusive.
        let network_states = match self.probe.inspect_network_or_lock(&candidates) {
            NetworkInspection::Blocked => {
                self.window = None;
                return None;
            }
            NetworkInspection::Checked(states) => {
                if states.len() != candidates.len()
                    || states
                        .iter()
                        .any(|s| matches!(s, NetworkState::Active | NetworkState::Unknown))
                {
                    self.window = None;
                    return None;
                }
                states
            }
        };

        // Protected listeners and their post-baseline ancestors must not accrue
        // stop time; each eligible target needs its own full continuous interval
        // before stop or warning.
        let Some(target) = select_stop_target(&candidates, &network_states) else {
            self.window = None;
            return None;
        };
        let target_key = (target.sample.pid, target.started_at);

        // Condition 3: summed CPU growth of post-baseline processes stays below threshold.
        let cpu_now = candidates.iter().fold(Duration::ZERO, |acc, c| {
            acc.saturating_add(c.sample.cpu_time)
        });
        let pids_now: HashSet<u32> = candidates.iter().map(|c| c.sample.pid).collect();

        match &mut self.window {
            None => {
                self.window = Some(StallWindow {
                    started_at: now,
                    start_cpu: cpu_now,
                    pids: pids_now,
                    target: target_key,
                });
                None
            }
            Some(win) => {
                let new_process_appeared = pids_now.iter().any(|pid| !win.pids.contains(pid));
                let cpu_growth = cpu_now.saturating_sub(win.start_cpu);
                if win.target != target_key
                    || new_process_appeared
                    || cpu_growth >= self.config.cpu_threshold
                {
                    *win = StallWindow {
                        started_at: now,
                        start_cpu: cpu_now,
                        pids: pids_now,
                        target: target_key,
                    };
                    return None;
                }
                let stuck_for = now.saturating_duration_since(win.started_at);
                if stuck_for < self.config.limit {
                    return None;
                }
                let Some(identity) = self.probe.process_identity(target.sample.pid) else {
                    self.window = None;
                    return None;
                };
                if let (Some(sampled_start), Some(identity_start)) = (
                    target.started_at,
                    parse_identity_start_key(&identity.started_at),
                ) {
                    if identity_start != sampled_start {
                        // PID was reused between sampling and identity check; never signal.
                        self.window = None;
                        return None;
                    }
                }
                let key = (identity.pid, identity.started_at.clone());
                if self.acted.contains(&key) {
                    return None;
                }
                let target_sample = target.sample.clone();
                self.window = None;
                if self.config.auto_stop {
                    match self.probe.stop_single_process(&identity) {
                        Ok(true) => {
                            self.acted.insert(key);
                            Some(StallAction {
                                target: target_sample,
                                duration_stuck: stuck_for,
                                ended: true,
                            })
                        }
                        Ok(false) => {
                            // Process already exited, was protected, or identity changed.
                            None
                        }
                        Err(_) => {
                            // Stop attempt failed while the process was still alive; record
                            // once so the failure is visible and not retried in a tight loop.
                            self.acted.insert(key);
                            Some(StallAction {
                                target: target_sample,
                                duration_stuck: stuck_for,
                                ended: false,
                            })
                        }
                    }
                } else {
                    self.acted.insert(key);
                    Some(StallAction {
                        target: target_sample,
                        duration_stuck: stuck_for,
                        ended: false,
                    })
                }
            }
        }
    }
}

/// Parses `ProcessIdentity::started_at` into the same monotonic sort key used
/// by `CandidateProcess::started_at` (macOS `secs.usecs`, Linux ticks, Windows FILETIME).
fn parse_identity_start_key(started_at: &str) -> Option<u64> {
    if let Some((secs, usecs)) = started_at.split_once('.') {
        let s: u64 = secs.parse().ok()?;
        let u: u64 = usecs.parse().ok()?;
        Some(s.saturating_mul(1_000_000).saturating_add(u))
    } else {
        started_at.parse::<u64>().ok()
    }
}

/// Picks the deepest process of the newest descendant chain among post-baseline
/// candidates.
///
/// A chain's root is a candidate whose `ppid` is not itself in `candidates`.
/// Chains are ordered by root start time (newest wins), then max start time in
/// the chain, then root pid. Within the winning chain, the deepest descendant
/// wins, with newest start time and highest pid as tiebreakers.
pub fn select_deepest_of_newest_chain(
    candidates: &[CandidateProcess],
) -> Option<&CandidateProcess> {
    select_deepest_of_newest_chain_excluding(candidates, &HashSet::new())
}

/// Selects the stop target among `candidates`, excluding any candidate whose
/// [`NetworkState`] is not [`NetworkState::Clear`] together with its
/// post-baseline ancestors so excluding a listener or uninspectable process
/// never retargets its supervising parent.
///
/// Unrelated stuck siblings remain eligible. Returns `None` if `states` is
/// misaligned with `candidates` or no eligible candidate remains.
pub fn select_stop_target<'a>(
    candidates: &'a [CandidateProcess],
    states: &[NetworkState],
) -> Option<&'a CandidateProcess> {
    if candidates.is_empty() || states.len() != candidates.len() {
        return None;
    }
    let protected = protected_indices(candidates, states);
    select_deepest_of_newest_chain_excluding(candidates, &protected)
}

fn protected_indices(candidates: &[CandidateProcess], states: &[NetworkState]) -> HashSet<usize> {
    let idx_by_pid: HashMap<u32, usize> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (c.sample.pid, i))
        .collect();
    let mut protected = HashSet::new();
    for (i, &state) in states.iter().enumerate() {
        if state == NetworkState::Clear {
            continue;
        }
        // Protect this candidate and every post-baseline ancestor so excluding
        // a listener or uninspectable process never retargets its supervising parent.
        let mut cur = i;
        while protected.insert(cur) {
            let Some(&parent_idx) = idx_by_pid.get(&candidates[cur].sample.ppid) else {
                break;
            };
            cur = parent_idx;
        }
    }
    protected
}

fn select_deepest_of_newest_chain_excluding<'a>(
    candidates: &'a [CandidateProcess],
    excluded: &HashSet<usize>,
) -> Option<&'a CandidateProcess> {
    if candidates.is_empty() {
        return None;
    }
    let idx_by_pid: HashMap<u32, usize> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (c.sample.pid, i))
        .collect();

    // For each candidate, compute (chain_root_idx, depth).
    let mut chain_members: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for i in 0..candidates.len() {
        let mut cur = i;
        let mut depth = 0usize;
        let mut seen = HashSet::new();
        seen.insert(cur);
        while let Some(&parent_idx) = idx_by_pid.get(&candidates[cur].sample.ppid) {
            if !seen.insert(parent_idx) {
                break;
            }
            cur = parent_idx;
            depth += 1;
        }
        if !excluded.contains(&i) {
            chain_members.entry(cur).or_default().push((i, depth));
        }
    }

    let (_, members) = chain_members
        .into_iter()
        .max_by_key(|(root_idx, members)| {
            let root = &candidates[*root_idx];
            let max_member_start = members
                .iter()
                .map(|(idx, _)| candidates[*idx].started_at.unwrap_or(0))
                .max()
                .unwrap_or(0);
            (
                root.started_at.unwrap_or(0),
                max_member_start,
                root.sample.pid,
            )
        })?;

    let (best_idx, _) = members.into_iter().max_by_key(|(idx, depth)| {
        let c = &candidates[*idx];
        (*depth, c.started_at.unwrap_or(0), c.sample.pid)
    })?;

    candidates.get(best_idx)
}

/// Computes a deterministic metadata fingerprint of `root`, skipping `target/`
/// at the worktree root and never following symlinks.
pub fn worktree_fingerprint(root: &Path) -> u64 {
    let mut entries: Vec<(String, u8, u64, u128)> = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let rel = if prefix.is_empty() {
                name_str.into_owned()
            } else {
                format!("{prefix}/{name_str}")
            };
            if prefix.is_empty() && rel == "target" {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let ft = meta.file_type();
            let kind = if ft.is_symlink() {
                2
            } else if ft.is_dir() {
                1
            } else {
                0
            };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            entries.push((rel.clone(), kind, meta.len(), mtime));
            if ft.is_dir() && !ft.is_symlink() {
                stack.push((path, rel));
            }
        }
    }
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut hash: u64 = 0xcbf29ce484222325;
    for (rel, kind, len, mtime) in entries {
        for b in rel.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= u64::from(kind);
        hash = hash.wrapping_mul(0x100000001b3);
        for b in len.to_le_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        for b in mtime.to_le_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    hash
}

/// Redacts private paths (`worktree`, `state_dir`, `$HOME`/`$USERPROFILE`, and
/// user home directory segments) and launch secrets from a process command line.
pub fn redact_command_line(
    args: &[String],
    worktree: &Path,
    state_dir: &Path,
    secrets: &[String],
) -> String {
    let raw = args.join(" ");
    if raw.trim().is_empty() {
        return "<unknown>".into();
    }
    let mut replacements: Vec<(String, &'static str)> = Vec::new();
    let mut push_path = |path: &Path, placeholder: &'static str| {
        let s = path.to_string_lossy().into_owned();
        if !s.is_empty() {
            replacements.push((s, placeholder));
        }
        if let Ok(canon) = polyclave_os::canonical_real_path(path) {
            let cs = canon.to_string_lossy().into_owned();
            if !cs.is_empty() {
                replacements.push((cs, placeholder));
            }
        }
    };
    push_path(worktree, "<worktree>");
    push_path(state_dir, "<state>");
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(val) = std::env::var(var) {
            if !val.is_empty() {
                replacements.push((val, "~"));
            }
        }
    }
    // Longest prefix first so `<worktree>` / `<state>` win over `$HOME`.
    replacements.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
    replacements.dedup_by(|a, b| a.0 == b.0);

    let mut text = raw;
    for (prefix, placeholder) in replacements {
        text = text.replace(&prefix, placeholder);
    }
    text = redact_user_home_segments(&text);
    text = redact_complete(&text, secrets);

    let collapsed: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return "<unknown>".into();
    }
    const MAX_BYTES: usize = 512;
    if collapsed.len() <= MAX_BYTES {
        collapsed
    } else {
        let end = collapsed.floor_char_boundary(MAX_BYTES - 3);
        format!("{}...", &collapsed[..end])
    }
}

fn redact_user_home_segments(input: &str) -> String {
    let mut out = input.to_owned();
    for prefix in ["/Users/", "/home/"] {
        out = redact_prefix_segment(&out, prefix, "<home>");
    }
    // Also scrub Windows drive-letter Users segments (case-insensitive).
    out = redact_windows_users(&out);
    out
}

fn redact_prefix_segment(input: &str, prefix: &str, replacement: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        result.push_str(&rest[..idx]);
        let after = &rest[idx + prefix.len()..];
        let seg_len = after
            .find(|c: char| c == '/' || c == '\\' || c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(after.len());
        if seg_len > 0 {
            result.push_str(replacement);
            rest = &after[seg_len..];
        } else {
            result.push_str(prefix);
            rest = after;
        }
    }
    result.push_str(rest);
    result
}

fn redact_windows_users(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = ":\\users\\";
    let mut result = String::with_capacity(input.len());
    let mut offset = 0;
    while let Some(rel) = lower[offset..].find(needle) {
        let pos = offset + rel;
        if pos >= 1 && input.as_bytes()[pos - 1].is_ascii_alphabetic() {
            let start = pos - 1;
            result.push_str(&input[offset..start]);
            let after_idx = pos + needle.len();
            let after = &input[after_idx..];
            let seg_len = after
                .find(|c: char| c == '\\' || c == '/' || c.is_whitespace() || c == '"' || c == '\'')
                .unwrap_or(after.len());
            if seg_len > 0 {
                result.push_str("<home>");
                offset = after_idx + seg_len;
                continue;
            }
        }
        result.push_str(&input[offset..pos + needle.len()]);
        offset = pos + needle.len();
    }
    result.push_str(&input[offset..]);
    result
}

/// Records the stuck-command action as a turn event in `events` and sends one
/// host observation message to the lead's Hub session.
pub fn record_stuck_command(
    store: &Store,
    hub_session_id: &str,
    record: &StuckCommandRecord,
) -> Result<(), Error> {
    let payload = serde_json::to_string(record).map_err(|_| Error::Invalid("invalid record"))?;
    let turn_id = record.turn_id;
    store.write(move |db| {
        let stamp = now(db)?;
        db.execute(
            "INSERT INTO events(turn_id,event_kind,payload_json,created_at) VALUES(?1,?2,?3,?4)",
            params![turn_id, STUCK_COMMAND_EVENT_KIND, payload, stamp],
        )?;
        Ok(())
    })?;
    let intent = format!(
        "stall-watch:{}:{}:{}",
        record.run_id, record.turn_id, record.pid
    );
    let text = if record.ended {
        format!(
            "Host ended stuck command in Run {} (turn {}): pid {}, stuck for {}s, command: {}. The Worker CLI continues.",
            record.run_id,
            record.turn_id,
            record.pid,
            record.duration_stuck_secs,
            record.command_line
        )
    } else {
        format!(
            "Host observed stuck command (not ended) in Run {} (turn {}): pid {}, stuck for {}s, command: {}.",
            record.run_id,
            record.turn_id,
            record.pid,
            record.duration_stuck_secs,
            record.command_line
        )
    };
    match store.hub_enqueue_external(hub_session_id, &intent, &text) {
        Ok(_) | Err(Error::NotFound) => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct FakeProbe {
        baseline_captured: Cell<bool>,
        candidates: RefCell<Vec<CandidateProcess>>,
        fingerprint: Cell<u64>,
        waiting: Cell<bool>,
        stopped: RefCell<Vec<ProcessIdentity>>,
    }

    impl FakeProbe {
        fn new() -> Self {
            Self {
                baseline_captured: Cell::new(false),
                candidates: RefCell::new(Vec::new()),
                fingerprint: Cell::new(1),
                waiting: Cell::new(false),
                stopped: RefCell::new(Vec::new()),
            }
        }
    }

    impl StallProbe for &FakeProbe {
        fn capture_baseline(&self) {
            self.baseline_captured.set(true);
        }

        fn has_baseline(&self) -> bool {
            self.baseline_captured.get()
        }

        fn sample_post_baseline(&self) -> Vec<CandidateProcess> {
            self.candidates.borrow().clone()
        }

        fn worktree_fingerprint(&self) -> u64 {
            self.fingerprint.get()
        }

        fn is_waiting_on_network_or_lock(&self, _candidates: &[CandidateProcess]) -> bool {
            self.waiting.get()
        }

        fn process_identity(&self, pid: u32) -> Option<ProcessIdentity> {
            Some(ProcessIdentity {
                pid,
                started_at: format!("start-{pid}"),
            })
        }

        fn stop_single_process(&self, identity: &ProcessIdentity) -> std::io::Result<bool> {
            self.stopped.borrow_mut().push(identity.clone());
            Ok(true)
        }
    }

    fn cand(pid: u32, ppid: u32, started_at: u64, cpu_ms: u64, cmd: &str) -> CandidateProcess {
        CandidateProcess {
            sample: ProcessSample {
                pid,
                ppid,
                command_line: vec![cmd.into()],
                cpu_time: Duration::from_millis(cpu_ms),
            },
            started_at: Some(started_at),
        }
    }

    #[test]
    fn selects_deepest_process_of_newest_descendant_chain() {
        let candidates = vec![
            // Older chain (e.g. background server)
            cand(100, 10, 1000, 0, "node"),
            cand(101, 100, 1001, 0, "worker"),
            cand(102, 101, 1002, 0, "deep-old"),
            // Newer chain (stuck cargo test)
            cand(200, 10, 2000, 0, "sh"),
            cand(201, 200, 2001, 0, "cargo"),
            cand(202, 201, 2002, 0, "test-bin"),
        ];
        let target = select_deepest_of_newest_chain(&candidates).unwrap();
        assert_eq!(target.sample.pid, 202);
        assert_eq!(target.sample.command_line, vec!["test-bin"]);
    }

    #[test]
    fn four_conditions_all_required_and_auto_stop_off_records_only() {
        let probe = FakeProbe::new();
        let config = StallWatchConfig {
            limit: Duration::from_secs(600),
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: Duration::from_secs(5),
            auto_stop: true,
        };
        let mut watcher = StallWatcher::new(config, &probe);
        let t0 = Instant::now();

        // Before first output / baseline: never acts.
        probe
            .candidates
            .replace(vec![cand(50, 10, 100, 0, "sleep")]);
        assert!(watcher.poll(t0 + Duration::from_secs(700)).is_none());

        // First output captures baseline.
        watcher.on_output(t0);
        assert!(probe.baseline_captured.get());

        // Empty post-baseline processes: silence alone never ends anything.
        probe.candidates.replace(Vec::new());
        assert!(watcher.poll(t0 + Duration::from_secs(5)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(700)).is_none());

        // Sleeping child appears; waiting on network/lock blocks stall.
        probe
            .candidates
            .replace(vec![cand(50, 10, 100, 0, "sleep")]);
        probe.waiting.set(true);
        assert!(watcher.poll(t0 + Duration::from_secs(710)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(1400)).is_none());
        assert!(probe.stopped.borrow().is_empty());

        // Clear waiting: window starts at 1410, still under limit at 2009, ends target at 2015.
        probe.waiting.set(false);
        assert!(watcher.poll(t0 + Duration::from_secs(1410)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(2009)).is_none());
        let action = watcher.poll(t0 + Duration::from_secs(2015)).unwrap();
        assert_eq!(action.target.pid, 50);
        assert!(action.ended);
        assert_eq!(probe.stopped.borrow().len(), 1);

        // Record-only mode (from_limit_minutes(0)): records without stopping.
        let probe2 = FakeProbe::new();
        let cfg0 = StallWatchConfig::from_limit_minutes(0);
        assert!(!cfg0.auto_stop);
        assert_eq!(cfg0.limit, DEFAULT_STALL_LIMIT);
        let mut watcher0 = StallWatcher::new(cfg0, &probe2);
        watcher0.on_output(t0);
        probe2
            .candidates
            .replace(vec![cand(60, 10, 200, 0, "sleep")]);
        assert!(watcher0.poll(t0 + Duration::from_secs(5)).is_none());
        let obs = watcher0.poll(t0 + Duration::from_secs(605)).unwrap();
        assert_eq!(obs.target.pid, 60);
        assert!(!obs.ended);
        assert!(probe2.stopped.borrow().is_empty());
        // Does not double-report the same process.
        assert!(watcher0.poll(t0 + Duration::from_secs(1300)).is_none());
    }

    #[test]
    fn worktree_fingerprint_ignores_target_dir_and_detects_other_changes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("target")).unwrap();
        std::fs::write(dir.path().join("src.rs"), "a").unwrap();
        let fp1 = worktree_fingerprint(dir.path());

        // Writing inside target/ does not change fingerprint.
        std::fs::write(dir.path().join("target/build.log"), "noise").unwrap();
        let fp2 = worktree_fingerprint(dir.path());
        assert_eq!(fp1, fp2);

        // Writing outside target/ changes fingerprint.
        std::fs::write(dir.path().join("src.rs"), "ab").unwrap();
        let fp3 = worktree_fingerprint(dir.path());
        assert_ne!(fp2, fp3);
    }

    #[test]
    fn redact_command_line_strips_private_paths_and_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let wt = dir.path().join("worktree");
        let state = dir.path().join("state");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let unix_home_sample = ["/", "Users", "/alice/secret-proj/file.rs"].concat();
        let win_home_sample = ["C:", "\\", "Users", "\\Bob\\repo\\a.rs"].concat();
        let args = vec![
            format!("{}/bin/test", wt.display()),
            format!("--state={}/tmp", state.display()),
            unix_home_sample,
            win_home_sample,
            "tok=supersecret123".into(),
        ];
        let redacted = redact_command_line(&args, &wt, &state, &["supersecret123".into()]);
        assert!(redacted.contains("<worktree>/bin/test"), "{redacted}");
        assert!(redacted.contains("--state=<state>/tmp"), "{redacted}");
        assert!(!redacted.contains("alice"), "{redacted}");
        assert!(!redacted.contains("Bob"), "{redacted}");
        assert!(!redacted.contains("supersecret123"), "{redacted}");
    }

    #[test]
    fn pid_reuse_mismatch_skips_stop_and_stop_error_records_not_ended_once() {
        struct CustomProbe {
            baseline_captured: Cell<bool>,
            candidates: RefCell<Vec<CandidateProcess>>,
            identity_started_at: RefCell<String>,
            stop_mode: Cell<u8>, // 0 = Ok(true), 1 = Ok(false), 2 = Err(PermissionDenied)
            stop_calls: Cell<usize>,
        }

        impl StallProbe for &CustomProbe {
            fn capture_baseline(&self) {
                self.baseline_captured.set(true);
            }
            fn has_baseline(&self) -> bool {
                self.baseline_captured.get()
            }
            fn sample_post_baseline(&self) -> Vec<CandidateProcess> {
                self.candidates.borrow().clone()
            }
            fn worktree_fingerprint(&self) -> u64 {
                1
            }
            fn is_waiting_on_network_or_lock(&self, _: &[CandidateProcess]) -> bool {
                false
            }
            fn process_identity(&self, pid: u32) -> Option<ProcessIdentity> {
                Some(ProcessIdentity {
                    pid,
                    started_at: self.identity_started_at.borrow().clone(),
                })
            }
            fn stop_single_process(&self, _: &ProcessIdentity) -> std::io::Result<bool> {
                self.stop_calls.set(self.stop_calls.get() + 1);
                match self.stop_mode.get() {
                    0 => Ok(true),
                    1 => Ok(false),
                    _ => Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "eperm",
                    )),
                }
            }
        }

        let probe = CustomProbe {
            baseline_captured: Cell::new(false),
            candidates: RefCell::new(vec![cand(77, 10, 1000, 0, "sleep")]),
            identity_started_at: RefCell::new("2000".into()), // mismatch vs sampled 1000
            stop_mode: Cell::new(0),
            stop_calls: Cell::new(0),
        };
        let cfg = StallWatchConfig {
            limit: Duration::from_secs(60),
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: Duration::from_secs(5),
            auto_stop: true,
        };
        let mut watcher = StallWatcher::new(cfg, &probe);
        let t0 = Instant::now();
        watcher.on_output(t0);

        // 1) PID reuse mismatch: never calls stop_single_process.
        assert!(watcher.poll(t0 + Duration::from_secs(5)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(70)).is_none());
        assert_eq!(probe.stop_calls.get(), 0);

        // 2) Matching identity, stop returns Ok(false) (already exited): returns None, not acted.
        probe.identity_started_at.replace("1000".into());
        probe.stop_mode.set(1);
        assert!(watcher.poll(t0 + Duration::from_secs(75)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(140)).is_none());
        assert_eq!(probe.stop_calls.get(), 1);

        // 3) Stop returns Err(_): records ended=false once, and does not retry.
        probe.stop_mode.set(2);
        assert!(watcher.poll(t0 + Duration::from_secs(145)).is_none());
        let action = watcher.poll(t0 + Duration::from_secs(210)).unwrap();
        assert_eq!(action.target.pid, 77);
        assert!(!action.ended);
        assert_eq!(probe.stop_calls.get(), 2);

        // Subsequent polls past limit do not retry the same (pid, started_at).
        assert!(watcher.poll(t0 + Duration::from_secs(215)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(290)).is_none());
        assert_eq!(probe.stop_calls.get(), 2);
    }

    struct InspectProbe {
        baseline_captured: Cell<bool>,
        candidates: RefCell<Vec<CandidateProcess>>,
        inspection: RefCell<NetworkInspection>,
        identity_calls: Cell<usize>,
        stopped: RefCell<Vec<ProcessIdentity>>,
    }

    impl InspectProbe {
        fn new(candidates: Vec<CandidateProcess>, inspection: NetworkInspection) -> Self {
            Self {
                baseline_captured: Cell::new(false),
                candidates: RefCell::new(candidates),
                inspection: RefCell::new(inspection),
                identity_calls: Cell::new(0),
                stopped: RefCell::new(Vec::new()),
            }
        }
    }

    impl StallProbe for &InspectProbe {
        fn capture_baseline(&self) {
            self.baseline_captured.set(true);
        }
        fn has_baseline(&self) -> bool {
            self.baseline_captured.get()
        }
        fn sample_post_baseline(&self) -> Vec<CandidateProcess> {
            self.candidates.borrow().clone()
        }
        fn worktree_fingerprint(&self) -> u64 {
            1
        }
        fn is_waiting_on_network_or_lock(&self, _: &[CandidateProcess]) -> bool {
            matches!(*self.inspection.borrow(), NetworkInspection::Blocked)
        }
        fn inspect_network_or_lock(&self, _: &[CandidateProcess]) -> NetworkInspection {
            self.inspection.borrow().clone()
        }
        fn process_identity(&self, pid: u32) -> Option<ProcessIdentity> {
            self.identity_calls.set(self.identity_calls.get() + 1);
            Some(ProcessIdentity {
                pid,
                started_at: format!("start-{pid}"),
            })
        }
        fn stop_single_process(&self, identity: &ProcessIdentity) -> std::io::Result<bool> {
            self.stopped.borrow_mut().push(identity.clone());
            Ok(true)
        }
    }

    #[test]
    fn select_stop_target_excludes_listeners_and_supervisors_without_exempting_siblings() {
        // Supervising parent chain -> listener: nothing eligible.
        let listener_tree = vec![
            cand(100, 10, 1000, 0, "sh"),
            cand(101, 100, 1001, 0, "subsh"),
            cand(102, 101, 1002, 0, "dev-server"),
        ];
        assert!(select_stop_target(
            &listener_tree,
            &[
                NetworkState::Clear,
                NetworkState::Clear,
                NetworkState::Listening
            ]
        )
        .is_none());

        // Same supervising shell spawns both listener and unrelated stuck sibling.
        // Listener and shell are excluded; stuck sibling remains eligible.
        let shared_parent = vec![
            cand(100, 10, 1000, 0, "sh"),
            cand(101, 100, 1002, 0, "dev-server"),
            cand(102, 100, 1001, 0, "sleep"),
        ];
        let target = select_stop_target(
            &shared_parent,
            &[
                NetworkState::Clear,
                NetworkState::Listening,
                NetworkState::Clear,
            ],
        )
        .unwrap();
        assert_eq!(target.sample.pid, 102);

        // Separate chains: a newer listener must not exempt an older stuck sibling.
        let separate_chains = vec![
            cand(100, 10, 1000, 0, "sh-stuck"),
            cand(101, 100, 1001, 0, "sleep"),
            cand(200, 10, 2000, 0, "sh-server"),
            cand(201, 200, 2001, 0, "dev-server"),
        ];
        let target = select_stop_target(
            &separate_chains,
            &[
                NetworkState::Clear,
                NetworkState::Clear,
                NetworkState::Clear,
                NetworkState::Listening,
            ],
        )
        .unwrap();
        assert_eq!(target.sample.pid, 101);

        // Unknown candidate protects itself and its supervising parent; misaligned
        // state slice fails closed.
        let unknown_tree = vec![
            cand(300, 10, 3000, 0, "sh"),
            cand(301, 300, 3001, 0, "mystery"),
        ];
        assert!(
            select_stop_target(&unknown_tree, &[NetworkState::Clear, NetworkState::Unknown])
                .is_none()
        );
        assert!(select_stop_target(&unknown_tree, &[NetworkState::Clear]).is_none());
    }

    #[test]
    fn watcher_protects_listener_and_supervisor_and_stops_unrelated_sibling() {
        let cfg = StallWatchConfig {
            limit: Duration::from_secs(60),
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: Duration::from_secs(5),
            auto_stop: true,
        };
        let t0 = Instant::now();

        // 1) Listener under supervising shell: neither listener nor shell is touched.
        let only_listener = InspectProbe::new(
            vec![
                cand(100, 10, 1000, 0, "sh"),
                cand(101, 100, 1001, 0, "dev-server"),
            ],
            NetworkInspection::Checked(vec![NetworkState::Clear, NetworkState::Listening]),
        );
        let mut watcher = StallWatcher::new(cfg, &only_listener);
        watcher.on_output(t0);
        assert!(watcher.poll(t0 + Duration::from_secs(5)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(70)).is_none());
        assert_eq!(only_listener.identity_calls.get(), 0);
        assert!(only_listener.stopped.borrow().is_empty());

        // 2) Listener + unrelated stuck sibling under same shell: stops only sibling.
        let mixed = InspectProbe::new(
            vec![
                cand(200, 10, 2000, 0, "sh"),
                cand(201, 200, 2002, 0, "dev-server"),
                cand(202, 200, 2001, 0, "sleep"),
            ],
            NetworkInspection::Checked(vec![
                NetworkState::Clear,
                NetworkState::Listening,
                NetworkState::Clear,
            ]),
        );
        let mut watcher = StallWatcher::new(cfg, &mixed);
        watcher.on_output(t0);
        assert!(watcher.poll(t0 + Duration::from_secs(5)).is_none());
        let action = watcher.poll(t0 + Duration::from_secs(70)).unwrap();
        assert_eq!(action.target.pid, 202);
        assert!(action.ended);
        assert_eq!(mixed.stopped.borrow().len(), 1);
        assert_eq!(mixed.stopped.borrow()[0].pid, 202);

        // 3) Disabled mode (auto_stop = false): listener alone produces no observation.
        let cfg_off = StallWatchConfig {
            auto_stop: false,
            ..cfg
        };
        let mut watcher_off = StallWatcher::new(cfg_off, &only_listener);
        watcher_off.on_output(t0);
        assert!(watcher_off.poll(t0 + Duration::from_secs(5)).is_none());
        assert!(watcher_off.poll(t0 + Duration::from_secs(70)).is_none());
        assert_eq!(only_listener.identity_calls.get(), 0);
        assert!(only_listener.stopped.borrow().is_empty());
    }

    #[test]
    fn watcher_never_signals_on_unknown_inspection_and_resets_window() {
        let cfg = StallWatchConfig {
            limit: Duration::from_secs(60),
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: Duration::from_secs(5),
            auto_stop: true,
        };
        let t0 = Instant::now();
        let probe = InspectProbe::new(
            vec![
                cand(400, 10, 4000, 0, "sh"),
                cand(401, 400, 4001, 0, "sleep"),
            ],
            NetworkInspection::Checked(vec![NetworkState::Clear, NetworkState::Clear]),
        );
        let mut watcher = StallWatcher::new(cfg, &probe);
        watcher.on_output(t0);

        // Initial clear poll starts window at t0 + 5s.
        assert!(watcher.poll(t0 + Duration::from_secs(5)).is_none());

        // Inspection turns Unknown at limit: must NOT signal and must reset window.
        probe.inspection.replace(NetworkInspection::Checked(vec![
            NetworkState::Clear,
            NetworkState::Unknown,
        ]));
        assert!(watcher.poll(t0 + Duration::from_secs(70)).is_none());
        assert_eq!(probe.identity_calls.get(), 0);
        assert!(probe.stopped.borrow().is_empty());

        // Returning to Clear starts a fresh window at t0 + 75s rather than firing.
        probe.inspection.replace(NetworkInspection::Checked(vec![
            NetworkState::Clear,
            NetworkState::Clear,
        ]));
        assert!(watcher.poll(t0 + Duration::from_secs(75)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(134)).is_none());
        let action = watcher.poll(t0 + Duration::from_secs(140)).unwrap();
        assert_eq!(action.target.pid, 401);
        assert!(action.ended);
        assert_eq!(probe.stopped.borrow().len(), 1);

        // Active traffic / lock (Blocked) also blocks even when another candidate is Listening.
        probe.inspection.replace(NetworkInspection::Blocked);
        assert!(watcher.poll(t0 + Duration::from_secs(145)).is_none());
        assert!(watcher.poll(t0 + Duration::from_secs(210)).is_none());
        assert_eq!(probe.stopped.borrow().len(), 1);
    }

    #[test]
    fn inspect_candidates_until_shares_single_deadline_and_short_circuits_active() {
        let base = Instant::now();
        let deadline = base + Duration::from_millis(250);
        let cands = vec![
            cand(1, 10, 100, 0, "a"),
            cand(2, 10, 101, 0, "b"),
            cand(3, 10, 102, 0, "c"),
            cand(4, 10, 103, 0, "d"),
        ];

        // Shared deadline passed identically to every PID; stops once expired
        // and marks remaining candidates Unknown.
        let mut ticks = 0usize;
        let mut seen = Vec::new();
        let res = inspect_candidates_until(
            &cands,
            deadline,
            || {
                ticks += 1;
                if ticks <= 2 {
                    base
                } else {
                    deadline
                }
            },
            |pid, dl| {
                assert_eq!(dl, deadline);
                seen.push(pid);
                if pid == 1 {
                    NetworkState::Listening
                } else {
                    NetworkState::Clear
                }
            },
        );
        assert_eq!(seen, vec![1, 2]);
        assert_eq!(
            res,
            NetworkInspection::Checked(vec![
                NetworkState::Listening,
                NetworkState::Clear,
                NetworkState::Unknown,
                NetworkState::Unknown,
            ])
        );

        // Active short-circuits immediately without inspecting later PIDs.
        let mut active_seen = Vec::new();
        let res = inspect_candidates_until(
            &cands,
            deadline,
            || base,
            |pid, dl| {
                assert_eq!(dl, deadline);
                active_seen.push(pid);
                match pid {
                    1 => NetworkState::Listening,
                    2 => NetworkState::Active,
                    _ => NetworkState::Clear,
                }
            },
        );
        assert_eq!(active_seen, vec![1, 2]);
        assert_eq!(res, NetworkInspection::Blocked);
    }

    #[test]
    fn newly_eligible_target_after_listener_protection_requires_full_interval() {
        struct TransitionProbe {
            baseline_captured: Cell<bool>,
            candidates: RefCell<Vec<CandidateProcess>>,
            inspection: RefCell<NetworkInspection>,
            identity_present: Cell<bool>,
            stopped: RefCell<Vec<ProcessIdentity>>,
        }

        impl TransitionProbe {
            fn new(candidates: Vec<CandidateProcess>, states: Vec<NetworkState>) -> Self {
                Self {
                    baseline_captured: Cell::new(false),
                    candidates: RefCell::new(candidates),
                    inspection: RefCell::new(NetworkInspection::Checked(states)),
                    identity_present: Cell::new(true),
                    stopped: RefCell::new(Vec::new()),
                }
            }

            fn set(&self, candidates: Vec<CandidateProcess>, states: Vec<NetworkState>) {
                self.candidates.replace(candidates);
                self.inspection.replace(NetworkInspection::Checked(states));
            }
        }

        impl StallProbe for &TransitionProbe {
            fn capture_baseline(&self) {
                self.baseline_captured.set(true);
            }
            fn has_baseline(&self) -> bool {
                self.baseline_captured.get()
            }
            fn sample_post_baseline(&self) -> Vec<CandidateProcess> {
                self.candidates.borrow().clone()
            }
            fn worktree_fingerprint(&self) -> u64 {
                1
            }
            fn is_waiting_on_network_or_lock(&self, _: &[CandidateProcess]) -> bool {
                matches!(*self.inspection.borrow(), NetworkInspection::Blocked)
            }
            fn inspect_network_or_lock(&self, _: &[CandidateProcess]) -> NetworkInspection {
                self.inspection.borrow().clone()
            }
            fn process_identity(&self, pid: u32) -> Option<ProcessIdentity> {
                self.identity_present.get().then(|| {
                    let started_at = self
                        .candidates
                        .borrow()
                        .iter()
                        .find(|c| c.sample.pid == pid)
                        .and_then(|c| c.started_at)
                        .map_or_else(|| format!("start-{pid}"), |s| s.to_string());
                    ProcessIdentity { pid, started_at }
                })
            }
            fn stop_single_process(&self, identity: &ProcessIdentity) -> std::io::Result<bool> {
                self.stopped.borrow_mut().push(identity.clone());
                Ok(true)
            }
        }

        let cfg = StallWatchConfig {
            limit: Duration::from_secs(60),
            cpu_threshold: STALL_CPU_GROWTH_THRESHOLD,
            poll_interval: Duration::from_secs(5),
            auto_stop: true,
        };
        let t0 = Instant::now();
        let secs = Duration::from_secs;

        // 1a) Listener only: closes (Listening -> Clear) BEFORE threshold.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Listening],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());
            assert!(watcher.poll(t0 + secs(30)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(35)).is_none());
            assert!(watcher.poll(t0 + secs(65)).is_none());
            assert!(watcher.poll(t0 + secs(94)).is_none());
            assert!(probe.stopped.borrow().is_empty());
            let action = watcher.poll(t0 + secs(100)).unwrap();
            assert_eq!(action.target.pid, 101);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }

        // 1b) Listener only: disappears BEFORE threshold, leaving ancestor shell.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Listening],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());
            assert!(watcher.poll(t0 + secs(30)).is_none());

            probe.set(
                vec![cand(100, 10, 1000, 0, "sh")],
                vec![NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(35)).is_none());
            assert!(watcher.poll(t0 + secs(65)).is_none());
            assert!(watcher.poll(t0 + secs(94)).is_none());
            assert!(probe.stopped.borrow().is_empty());
            let action = watcher.poll(t0 + secs(100)).unwrap();
            assert_eq!(action.target.pid, 100);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }

        // 2a) Listener only: closes AFTER threshold.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Listening],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());
            assert!(watcher.poll(t0 + secs(70)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(75)).is_none());
            assert!(watcher.poll(t0 + secs(134)).is_none());
            assert!(probe.stopped.borrow().is_empty());
            let action = watcher.poll(t0 + secs(140)).unwrap();
            assert_eq!(action.target.pid, 101);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }

        // 2b) Listener only: disappears AFTER threshold, leaving ancestor shell.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Listening],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());
            assert!(watcher.poll(t0 + secs(70)).is_none());

            probe.set(
                vec![cand(100, 10, 1000, 0, "sh")],
                vec![NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(75)).is_none());
            assert!(watcher.poll(t0 + secs(134)).is_none());
            assert!(probe.stopped.borrow().is_empty());
            let action = watcher.poll(t0 + secs(140)).unwrap();
            assert_eq!(action.target.pid, 100);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }

        // 2c) Warning mode (auto_stop = false): listener closes AFTER threshold.
        {
            let cfg_warn = StallWatchConfig {
                auto_stop: false,
                ..cfg
            };
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Listening],
            );
            let mut watcher = StallWatcher::new(cfg_warn, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());
            assert!(watcher.poll(t0 + secs(70)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(75)).is_none());
            assert!(watcher.poll(t0 + secs(134)).is_none());
            let warn = watcher.poll(t0 + secs(140)).unwrap();
            assert_eq!(warn.target.pid, 101);
            assert!(!warn.ended);
            assert_eq!(warn.duration_stuck, secs(65));
            assert!(probe.stopped.borrow().is_empty());
            // Once-only preserved.
            assert!(watcher.poll(t0 + secs(205)).is_none());
        }

        // 3a) Mixed same-parent chain: newer listener closes BEFORE threshold
        // while older unrelated sibling was continuously eligible.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1002, 0, "dev-server"),
                    cand(102, 100, 1001, 0, "sleep"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Listening,
                    NetworkState::Clear,
                ],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1002, 0, "dev-server"),
                    cand(102, 100, 1001, 0, "sleep"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Clear,
                    NetworkState::Clear,
                ],
            );
            assert!(watcher.poll(t0 + secs(35)).is_none());
            assert!(watcher.poll(t0 + secs(65)).is_none());
            assert!(watcher.poll(t0 + secs(94)).is_none());
            assert!(probe.stopped.borrow().is_empty());
            let action = watcher.poll(t0 + secs(100)).unwrap();
            assert_eq!(action.target.pid, 101);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }

        // 3b) Mixed same-parent chain: listener disappears BEFORE threshold;
        // continuously eligible sibling still stops on time, then newly exposed
        // ancestor needs a full interval.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1002, 0, "dev-server"),
                    cand(102, 100, 1001, 0, "sleep"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Listening,
                    NetworkState::Clear,
                ],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(102, 100, 1001, 0, "sleep"),
                ],
                vec![NetworkState::Clear, NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(35)).is_none());
            assert!(watcher.poll(t0 + secs(64)).is_none());
            let action = watcher.poll(t0 + secs(70)).unwrap();
            assert_eq!(action.target.pid, 102);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));

            probe.set(
                vec![cand(100, 10, 1000, 0, "sh")],
                vec![NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(75)).is_none());
            assert!(watcher.poll(t0 + secs(134)).is_none());
            let action2 = watcher.poll(t0 + secs(140)).unwrap();
            assert_eq!(action2.target.pid, 100);
            assert!(action2.ended);
            assert_eq!(action2.duration_stuck, secs(65));
        }

        // 3c) Mixed same-parent chain in warning mode: sibling warned at threshold,
        // listener closes AFTER threshold and must wait a full interval before warning.
        {
            let cfg_warn = StallWatchConfig {
                auto_stop: false,
                ..cfg
            };
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1002, 0, "dev-server"),
                    cand(102, 100, 1001, 0, "sleep"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Listening,
                    NetworkState::Clear,
                ],
            );
            let mut watcher = StallWatcher::new(cfg_warn, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());
            let warn_sib = watcher.poll(t0 + secs(65)).unwrap();
            assert_eq!(warn_sib.target.pid, 102);
            assert!(!warn_sib.ended);
            assert!(watcher.poll(t0 + secs(70)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1002, 0, "dev-server"),
                    cand(102, 100, 1001, 0, "sleep"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Clear,
                    NetworkState::Clear,
                ],
            );
            assert!(watcher.poll(t0 + secs(75)).is_none());
            assert!(watcher.poll(t0 + secs(134)).is_none());
            let warn_srv = watcher.poll(t0 + secs(140)).unwrap();
            assert_eq!(warn_srv.target.pid, 101);
            assert!(!warn_srv.ended);
            assert_eq!(warn_srv.duration_stuck, secs(65));
        }

        // 4a) Separate chains: newer listener disappears BEFORE threshold, exposing
        // its supervising shell above an older continuously eligible sibling.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh-stuck"),
                    cand(101, 100, 1001, 0, "sleep"),
                    cand(200, 10, 2000, 0, "sh-server"),
                    cand(201, 200, 2001, 0, "dev-server"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Clear,
                    NetworkState::Clear,
                    NetworkState::Listening,
                ],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh-stuck"),
                    cand(101, 100, 1001, 0, "sleep"),
                    cand(200, 10, 2000, 0, "sh-server"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Clear,
                    NetworkState::Clear,
                ],
            );
            assert!(watcher.poll(t0 + secs(35)).is_none());
            assert!(watcher.poll(t0 + secs(65)).is_none());
            assert!(watcher.poll(t0 + secs(94)).is_none());
            assert!(probe.stopped.borrow().is_empty());
            let action = watcher.poll(t0 + secs(100)).unwrap();
            assert_eq!(action.target.pid, 200);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }

        // 4b) Separate chains: older listener closes BEFORE threshold while newer
        // unrelated sibling is continuously eligible -> newer sibling stops on time.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh-server"),
                    cand(101, 100, 1001, 0, "dev-server"),
                    cand(200, 10, 2000, 0, "sh-stuck"),
                    cand(201, 200, 2001, 0, "sleep"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Listening,
                    NetworkState::Clear,
                    NetworkState::Clear,
                ],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh-server"),
                    cand(101, 100, 1001, 0, "dev-server"),
                    cand(200, 10, 2000, 0, "sh-stuck"),
                    cand(201, 200, 2001, 0, "sleep"),
                ],
                vec![
                    NetworkState::Clear,
                    NetworkState::Clear,
                    NetworkState::Clear,
                    NetworkState::Clear,
                ],
            );
            assert!(watcher.poll(t0 + secs(35)).is_none());
            assert!(watcher.poll(t0 + secs(64)).is_none());
            let action = watcher.poll(t0 + secs(70)).unwrap();
            assert_eq!(action.target.pid, 201);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }

        // 5) Flap Clear -> Listening -> Clear resets the eligible interval;
        // missing process_identity clears the window instead of reusing stale time.
        {
            let probe = TransitionProbe::new(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Listening],
            );
            let mut watcher = StallWatcher::new(cfg, &probe);
            watcher.on_output(t0);
            assert!(watcher.poll(t0 + secs(5)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(35)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Listening],
            );
            assert!(watcher.poll(t0 + secs(40)).is_none());

            probe.set(
                vec![
                    cand(100, 10, 1000, 0, "sh"),
                    cand(101, 100, 1001, 0, "dev-server"),
                ],
                vec![NetworkState::Clear, NetworkState::Clear],
            );
            assert!(watcher.poll(t0 + secs(60)).is_none());
            assert!(watcher.poll(t0 + secs(119)).is_none());

            // Identity lookup failure at limit clears the window.
            probe.identity_present.set(false);
            assert!(watcher.poll(t0 + secs(125)).is_none());
            probe.identity_present.set(true);
            assert!(watcher.poll(t0 + secs(130)).is_none());
            assert!(watcher.poll(t0 + secs(189)).is_none());
            let action = watcher.poll(t0 + secs(195)).unwrap();
            assert_eq!(action.target.pid, 101);
            assert!(action.ended);
            assert_eq!(action.duration_stuck, secs(65));
        }
    }
}
