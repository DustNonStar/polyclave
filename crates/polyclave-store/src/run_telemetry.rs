//! Usage and subscription quota telemetry for one Run Attempt.
//!
//! The parsers are pure functions of output the host already has. They start no
//! process, make no request and call no model. [`TelemetryObserver`] reads one
//! turn line by line; the end of the file stores one row per turn.
//!
//! A value the vendor did not report stays unknown and is never a zero. No plan
//! or speed multiplier is applied. Text fields accept only short identifiers and
//! refuse known credential forms and email addresses.

use crate::{decode_enum, enum_value, now, Error, Result as StoreResult, Store};
use polyclave_proto::Vendor;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

// ---------------------------------------------------------------------------
// Values

/// A short public identifier, such as a model name or a version.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Label(String);

impl Label {
    /// `None` for anything that is not a plain identifier or looks like a
    /// credential, an account resource name or an email address.
    pub fn new(text: &str) -> Option<Self> {
        const SECRET_PREFIXES: [&str; 12] = [
            "sk-", "sk_", "ghp_", "gho_", "ghu_", "ghs_", "github_", "xox", "akia", "aiza", "eyj",
            "arn:",
        ];
        let text = text.trim();
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"._-:/[]+@".contains(&b);
        let folded = text.to_ascii_lowercase();
        // Vertex model names end in `@<date>`; every other `@` may be an email.
        let version_suffix = text.split_once('@').is_none_or(|(_, suffix)| {
            !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
        });
        let safe = !text.is_empty()
            && text.len() <= 128
            && text.bytes().all(plain)
            && version_suffix
            && !folded
                .split(['/', ':'])
                .chain([folded.as_str()])
                .any(|part| SECRET_PREFIXES.iter().any(|p| part.starts_with(p)));
        safe.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Label {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(&text).ok_or("not a plain identifier")
    }
}

impl From<Label> for String {
    fn from(label: Label) -> Self {
        label.0
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementSource {
    VendorReported,
    Estimated,
    /// Measured by the host itself, such as the time a process ran.
    HostObserved,
    #[default]
    Unknown,
}

/// A value and where it came from. A missing value always has the source
/// `Unknown`, and a present one never does.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "RawMeasurement<T>")]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Measurement<T> {
    value: Option<T>,
    source: MeasurementSource,
}

#[derive(Deserialize)]
struct RawMeasurement<T> {
    value: Option<T>,
    source: MeasurementSource,
}

impl<T> TryFrom<RawMeasurement<T>> for Measurement<T> {
    type Error = &'static str;

    fn try_from(raw: RawMeasurement<T>) -> Result<Self, Self::Error> {
        if raw.value.is_some() == (raw.source == MeasurementSource::Unknown) {
            return Err("a measurement and its source disagree");
        }
        Ok(Self {
            value: raw.value,
            source: raw.source,
        })
    }
}

impl<T> Default for Measurement<T> {
    fn default() -> Self {
        Self {
            value: None,
            source: MeasurementSource::Unknown,
        }
    }
}

impl<T: Copy> Measurement<T> {
    pub fn reported(value: Option<T>) -> Self {
        Self::from_source(value, MeasurementSource::VendorReported)
    }

    pub fn estimated(value: Option<T>) -> Self {
        Self::from_source(value, MeasurementSource::Estimated)
    }

    pub fn observed(value: Option<T>) -> Self {
        Self::from_source(value, MeasurementSource::HostObserved)
    }

    fn from_source(value: Option<T>, source: MeasurementSource) -> Self {
        match value {
            Some(_) => Self { value, source },
            None => Self::default(),
        }
    }

    pub fn value(&self) -> Option<T> {
        self.value
    }

    pub fn source(&self) -> MeasurementSource {
        self.source
    }
}

// ---------------------------------------------------------------------------
// Telemetry

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InvocationSurface {
    SdkCli,
    Cli,
    ClaudeDesktop,
    Agy,
    Api,
    #[default]
    Unknown,
}

/// What was asked for and what the vendor says it used. An `effective_*` field
/// is never filled in from the request.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct InvocationTelemetry {
    pub provider: Option<Label>,
    pub requested_model: Option<Label>,
    pub effective_model: Option<Label>,
    pub requested_reasoning_effort: Option<Label>,
    pub effective_reasoning_effort: Option<Label>,
    pub requested_fast_mode: Option<bool>,
    pub effective_fast_mode: Option<bool>,
    pub agent_client_name: Option<Label>,
    pub agent_client_version: Option<Label>,
    pub invocation_surface: InvocationSurface,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct TokenUsageTelemetry {
    /// As the vendor counts it, see `input_includes_cache_read`.
    pub input_tokens: Measurement<u64>,
    pub output_tokens: Measurement<u64>,
    pub cache_read_tokens: Measurement<u64>,
    pub cache_write_tokens: Measurement<u64>,
    /// Part of `output_tokens`, where the vendor names it separately.
    #[serde(default)]
    pub reasoning_output_tokens: Measurement<u64>,
    /// Codex counts cached input in `input_tokens`, Claude does not. `None` if
    /// there is no input count or the vendor's convention is not known.
    #[serde(default)]
    pub input_includes_cache_read: Option<bool>,
    /// `5m`, `1h`, or `5m+1h` when both were written.
    pub cache_ttl_label: Option<Label>,
    /// The vendor's price for the usage. On a subscription this is not a bill.
    pub cost_usd: Measurement<f64>,
}

/// A vendor window other than the five-hour and the overall weekly one.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct QuotaWindow {
    pub label: Label,
    pub utilization_pct: Option<f64>,
    /// Unix milliseconds.
    pub reset_at: Option<i64>,
}

/// The state of a subscription account at one moment. The account may be shared,
/// so a snapshot never says which Run used the quota. Times are Unix
/// milliseconds.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct SubscriptionQuotaSnapshot {
    pub five_hour_utilization_pct: Option<f64>,
    pub five_hour_reset_at: Option<i64>,
    pub weekly_utilization_pct: Option<f64>,
    pub weekly_reset_at: Option<i64>,
    pub additional_windows: Vec<QuotaWindow>,
    pub collected_at: i64,
    pub source: MeasurementSource,
    /// Age of the vendor's data when it was collected.
    pub freshness_secs: Option<u64>,
    pub rate_limited: Option<bool>,
    pub extra_billing_triggered: Option<bool>,
    /// Other Runs active on the account. Read it with
    /// `concurrent_runs_known`: an empty list alone does not prove there are none.
    pub concurrent_active_run_ids: Vec<String>,
    pub concurrent_runs_known: bool,
}

impl SubscriptionQuotaSnapshot {
    /// `concurrent_run_ids` is `None` when the host did not check.
    pub fn new(collected_at: i64, concurrent_run_ids: Option<&[String]>) -> Self {
        let given = concurrent_run_ids.unwrap_or_default();
        let ids: Vec<String> = given
            .iter()
            .filter_map(|id| Label::new(id).map(String::from))
            .collect();
        Self {
            collected_at,
            concurrent_runs_known: concurrent_run_ids.is_some() && ids.len() == given.len(),
            concurrent_active_run_ids: ids,
            ..Self::default()
        }
    }

    /// More windows than any vendor has, so that output cannot grow a row.
    const MAX_ADDITIONAL_WINDOWS: usize = 32;

    fn set_window(&mut self, name: &str, utilization_pct: Option<f64>, reset_at: Option<i64>) {
        match name {
            "five_hour" => {
                self.five_hour_utilization_pct = utilization_pct;
                self.five_hour_reset_at = reset_at;
            }
            "seven_day" => {
                self.weekly_utilization_pct = utilization_pct;
                self.weekly_reset_at = reset_at;
            }
            other => {
                let Some(label) = Label::new(other) else {
                    return;
                };
                self.additional_windows.retain(|w| w.label != label);
                if self.additional_windows.len() >= Self::MAX_ADDITIONAL_WINDOWS {
                    return;
                }
                self.additional_windows.push(QuotaWindow {
                    label,
                    utilization_pct,
                    reset_at,
                });
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuotaChange {
    pub five_hour_pct: Option<f64>,
    pub weekly_pct: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct QuotaTelemetry {
    pub pre_run: Option<SubscriptionQuotaSnapshot>,
    pub post_run: Option<SubscriptionQuotaSnapshot>,
}

impl QuotaTelemetry {
    /// The change across the Run, or `None` when another Run was active or that
    /// was not checked. A window that reset in between has no known change. Use
    /// outside Polyclave is invisible here, so this is an upper bound.
    pub fn change_without_concurrent_runs(&self) -> Option<QuotaChange> {
        let (pre, post) = (self.pre_run.as_ref()?, self.post_run.as_ref()?);
        let alone = |s: &SubscriptionQuotaSnapshot| {
            s.concurrent_runs_known && s.concurrent_active_run_ids.is_empty()
        };
        if !alone(pre) || !alone(post) {
            return None;
        }
        let change = |from: Option<f64>, to: Option<f64>, resets: [Option<i64>; 2]| {
            let same_window = resets[0].is_some() && resets[0] == resets[1];
            same_window.then_some(to? - from?)
        };
        Some(QuotaChange {
            five_hour_pct: change(
                pre.five_hour_utilization_pct,
                post.five_hour_utilization_pct,
                [pre.five_hour_reset_at, post.five_hour_reset_at],
            ),
            weekly_pct: change(
                pre.weekly_utilization_pct,
                post.weekly_utilization_pct,
                [pre.weekly_reset_at, post.weekly_reset_at],
            ),
        })
    }
}

/// Why telemetry is missing. It never carries any of the output.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum TelemetryError {
    #[error("the output has no Claude Code event")]
    NoClaudeEvent,
    #[error("the vendor reported no usage")]
    UsageNotReported,
    #[error("the telemetry source could not be read")]
    SourceUnavailable,
    #[error("the telemetry collector panicked")]
    CollectorPanicked,
}

/// What the reported counters cover. Only `Turn` counters may be added up.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageCoverage {
    /// Exactly this turn.
    Turn,
    /// Steps seen before the turn ended without a total: a lower bound.
    PartialTurn,
    /// Nothing was reported, or the counters may include earlier turns.
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct RunTelemetry {
    pub run_id: Option<Label>,
    pub attempt_no: Option<u32>,
    pub invocation: InvocationTelemetry,
    pub usage: TokenUsageTelemetry,
    #[serde(default)]
    pub usage_coverage: UsageCoverage,
    pub quota: QuotaTelemetry,
    /// How long the host saw the turn's process run. Never a vendor figure.
    #[serde(default)]
    pub duration_ms: Measurement<u64>,
    /// Unix milliseconds of the last event that telemetry was read from.
    #[serde(default)]
    pub observed_at: Option<i64>,
    /// Set when collection failed, in which case the usage is unknown.
    pub collection_error: Option<TelemetryError>,
}

/// What the host knows about the invocation without reading any output.
#[derive(Clone, Debug, Default)]
pub struct TelemetryContext {
    pub run_id: Option<Label>,
    pub attempt_no: Option<u32>,
    pub requested_model: Option<Label>,
    pub requested_reasoning_effort: Option<Label>,
    pub requested_fast_mode: Option<bool>,
    pub surface: InvocationSurface,
    pub pre_run_quota: Option<SubscriptionQuotaSnapshot>,
    /// Unix milliseconds at which the output was read.
    pub collected_at: i64,
    /// Other Runs active on the account, `None` if the host did not check.
    pub concurrent_run_ids: Option<Vec<String>>,
}

impl TelemetryContext {
    fn unmeasured(&self) -> RunTelemetry {
        RunTelemetry {
            run_id: self.run_id.clone(),
            attempt_no: self.attempt_no,
            invocation: InvocationTelemetry {
                requested_model: self.requested_model.clone(),
                requested_reasoning_effort: self.requested_reasoning_effort.clone(),
                requested_fast_mode: self.requested_fast_mode,
                invocation_surface: self.surface,
                ..Default::default()
            },
            quota: QuotaTelemetry {
                pre_run: self.pre_run_quota.clone(),
                post_run: None,
            },
            ..Default::default()
        }
    }
}

/// Run a collector so that no failure in it, not even a panic, reaches the Run.
/// The caller always gets telemetry; at worst every measurement is unknown.
pub fn collect_telemetry_fail_open(
    context: &TelemetryContext,
    collect: impl FnOnce(&TelemetryContext) -> Result<RunTelemetry, TelemetryError>,
) -> RunTelemetry {
    let result = catch_unwind(AssertUnwindSafe(|| collect(context)))
        .unwrap_or(Err(TelemetryError::CollectorPanicked));
    result.unwrap_or_else(|error| RunTelemetry {
        collection_error: Some(error),
        ..context.unmeasured()
    })
}

// ---------------------------------------------------------------------------
// Claude Code

/// Read the output of `claude -p` in the `json` or `stream-json` format.
/// Unknown events and broken lines are skipped. A Run that was stopped before
/// its result event keeps its model and quota, with unknown usage.
pub fn parse_claude_sdk_cli_telemetry(
    output: &str,
    context: &TelemetryContext,
) -> Result<RunTelemetry, TelemetryError> {
    let events = match serde_json::from_str(output) {
        Ok(Value::Array(events)) => events,
        Ok(event) => vec![event],
        Err(_) => output
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect(),
    };

    let mut claude = ClaudeEvents::default();
    for event in &events {
        claude.observe(event, context, context.collected_at);
    }
    claude.telemetry(context)
}

/// What a stream of Claude Code events said, without any of its text.
#[derive(Clone, Debug, Default)]
struct ClaudeEvents {
    init: Option<ClaudeInit>,
    answered_by: Option<Label>,
    results: usize,
    /// From the last result.
    result_model: Option<Label>,
    result_fast_mode: Option<bool>,
    usage: TokenUsageTelemetry,
    quota: Option<SubscriptionQuotaSnapshot>,
}

#[derive(Clone, Debug)]
struct ClaudeInit {
    version: Option<Label>,
    model: Option<Label>,
    fast_mode: Option<bool>,
}

impl ClaudeEvents {
    /// `false` if the event carries no telemetry.
    fn observe(&mut self, event: &Value, context: &TelemetryContext, at: i64) -> bool {
        match event["type"].as_str() {
            Some("system") if event["subtype"] == "init" => {
                self.init = Some(ClaudeInit {
                    version: label(&event["claude_code_version"]),
                    model: label(&event["model"]),
                    fast_mode: fast_mode(&event["fast_mode_state"]),
                });
            }
            // A subagent may use another model. The CLI's own notices have a
            // placeholder name, which is not a label.
            Some("assistant") if event["parent_tool_use_id"].is_null() => {
                self.answered_by =
                    label(&event["message"]["model"]).or_else(|| self.answered_by.take());
            }
            Some("result") => {
                self.results += 1;
                self.result_model = only_model(event);
                self.result_fast_mode = fast_mode(&event["fast_mode_state"]);
                self.usage = claude_usage(event, self.results);
            }
            Some("rate_limit_event") => {
                let quota = self.quota.get_or_insert_with(|| {
                    SubscriptionQuotaSnapshot::new(at, context.concurrent_run_ids.as_deref())
                });
                quota.collected_at = at;
                quota.apply_claude_rate_limit(&event["rate_limit_info"]);
            }
            _ => return false,
        }
        true
    }

    fn telemetry(&self, context: &TelemetryContext) -> Result<RunTelemetry, TelemetryError> {
        if self.init.is_none()
            && self.answered_by.is_none()
            && self.results == 0
            && self.quota.is_none()
        {
            return Err(TelemetryError::NoClaudeEvent);
        }
        let init = self.init.as_ref();
        let mut telemetry = context.unmeasured();
        let invocation = &mut telemetry.invocation;
        invocation.provider = Label::new("claude");
        invocation.agent_client_name = Label::new("claude-code");
        invocation.agent_client_version = init.and_then(|init| init.version.clone());
        invocation.effective_model = self
            .answered_by
            .clone()
            .or_else(|| self.result_model.clone())
            .or_else(|| init?.model.clone());
        invocation.effective_fast_mode = self.result_fast_mode.or_else(|| init?.fast_mode);
        telemetry.usage = self.usage.clone();
        if telemetry.usage.is_reported() {
            // Every `claude -p` process counts from zero, resumed or not.
            telemetry.usage_coverage = UsageCoverage::Turn;
        }
        telemetry.quota.post_run = self.quota.clone();
        Ok(telemetry)
    }
}

/// Read the account usage object, with `utilization` in percent and `resets_at`
/// for each window. `None` if it names no window.
pub fn parse_claude_quota_usage(
    usage: &Value,
    collected_at: i64,
    freshness_secs: Option<u64>,
    concurrent_run_ids: Option<&[String]>,
) -> Option<SubscriptionQuotaSnapshot> {
    let mut snapshot = SubscriptionQuotaSnapshot::new(collected_at, concurrent_run_ids);
    let mut found = false;
    for (name, window) in usage.as_object()? {
        if name != "five_hour" && !name.starts_with("seven_day") {
            continue;
        }
        let used = percent(&window["utilization"], 1.0);
        if used.is_some() {
            found = true;
            snapshot.set_window(name, used, reset_time(&window["resets_at"]));
        }
    }
    snapshot.source = MeasurementSource::VendorReported;
    snapshot.freshness_secs = freshness_secs;
    found.then_some(snapshot)
}

impl SubscriptionQuotaSnapshot {
    /// One event describes one window, with `utilization` as a fraction. A limit
    /// hit or extra billing earlier in the Run is kept.
    fn apply_claude_rate_limit(&mut self, info: &Value) {
        if !info.is_object() {
            return;
        }
        self.source = MeasurementSource::VendorReported;
        if let Some(window) = info["rateLimitType"].as_str() {
            // A fraction above 1 cannot be told from a percentage.
            let used = percent(&info["utilization"], 100.0).filter(|pct| *pct <= 100.0);
            self.set_window(window, used, reset_time(&info["resetsAt"]));
        }
        let limited = match info["status"].as_str() {
            Some("rejected") => Some(true),
            Some("allowed" | "allowed_warning") => Some(false),
            _ => None,
        };
        self.rate_limited = sticky(self.rate_limited, limited);
        self.extra_billing_triggered = sticky(
            self.extra_billing_triggered,
            info["isUsingOverage"].as_bool(),
        );
    }
}

fn sticky(earlier: Option<bool>, now: Option<bool>) -> Option<bool> {
    match (earlier, now) {
        (Some(true), _) => earlier,
        (_, None) => earlier,
        _ => now,
    }
}

fn label(value: &Value) -> Option<Label> {
    Label::new(value.as_str()?)
}

/// `cooldown` means that fast mode is on but runs at the normal speed.
fn fast_mode(state: &Value) -> Option<bool> {
    match state.as_str()? {
        "on" => Some(true),
        "off" | "cooldown" => Some(false),
        _ => None,
    }
}

fn only_model(result: &Value) -> Option<Label> {
    let models = result["modelUsage"].as_object()?;
    (models.len() == 1).then(|| Label::new(models.keys().next()?))?
}

fn percent(value: &Value, scale: f64) -> Option<f64> {
    value
        .as_f64()
        .map(|v| v * scale)
        .filter(|pct| pct.is_finite() && *pct >= 0.0)
}

fn claude_usage(result: &Value, results: usize) -> TokenUsageTelemetry {
    let usage = &result["usage"];
    // `usage` covers one result. After several, only the running total of
    // `modelUsage` covers the whole Attempt.
    let tokens = |name: &str, total: &str| {
        Measurement::reported(if results == 1 {
            usage[name].as_u64()
        } else {
            result["modelUsage"].as_object().and_then(|models| {
                models
                    .values()
                    .map(|model| model[total].as_u64())
                    .reduce(|sum, next| sum?.checked_add(next?))?
            })
        })
    };
    let written = |name: &str| {
        usage["cache_creation"][name]
            .as_u64()
            .is_some_and(|tokens| tokens > 0)
    };
    let ttl = match (
        written("ephemeral_5m_input_tokens"),
        written("ephemeral_1h_input_tokens"),
    ) {
        (true, true) => Some("5m+1h"),
        (true, false) => Some("5m"),
        (false, true) => Some("1h"),
        (false, false) => None,
    };
    let input_tokens = tokens("input_tokens", "inputTokens");
    TokenUsageTelemetry {
        input_tokens,
        input_includes_cache_read: input_tokens.value().map(|_| false),
        reasoning_output_tokens: Measurement::default(),
        output_tokens: tokens("output_tokens", "outputTokens"),
        cache_read_tokens: tokens("cache_read_input_tokens", "cacheReadInputTokens"),
        cache_write_tokens: tokens("cache_creation_input_tokens", "cacheCreationInputTokens"),
        cache_ttl_label: ttl.and_then(Label::new),
        cost_usd: Measurement::reported(
            result["total_cost_usd"]
                .as_f64()
                .filter(|cost| cost.is_finite() && *cost >= 0.0),
        ),
    }
}

/// Unix milliseconds from Unix seconds or an RFC 3339 time.
fn reset_time(value: &Value) -> Option<i64> {
    match value.as_str() {
        Some(text) => rfc3339_ms(text),
        None => value.as_i64()?.checked_mul(1000).filter(|ms| *ms > 0),
    }
}

fn rfc3339_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if !text.is_ascii() || bytes.len() < 20 {
        return None;
    }
    for (at, separator) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
        if bytes[at] != separator {
            return None;
        }
    }
    let number = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse::<i64>().ok())?
    };
    let (year, month, day) = (
        number(&text[..4])?,
        number(&text[5..7])?,
        number(&text[8..10])?,
    );
    let (hour, minute, second) = (
        number(&text[11..13])?,
        number(&text[14..16])?,
        number(&text[17..19])?,
    );
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // The fraction of a second does not matter for a reset time.
    let zone = text[19..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset_minutes = match zone.as_bytes() {
        b"Z" => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let minutes = number(&zone[1..3])? * 60 + number(&zone[4..6])?;
            if *sign == b'-' {
                -minutes
            } else {
                minutes
            }
        }
        _ => return None,
    };
    // Days since 1970-01-01, counting years from March so a leap day is last.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days =
        y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day
            - 719_469;
    let minutes = (days * 24 + hour) * 60 + minute - offset_minutes;
    Some((minutes * 60 + second) * 1000)
}

// ---------------------------------------------------------------------------
// Codex, dsh and agy

/// The first of `names` that `object` has decides the value, so a broken field
/// is unknown and never replaced by another one. `a.b` names a nested field.
fn count(object: &Value, names: &[&str]) -> Measurement<u64> {
    let field = names.iter().find_map(|name| {
        name.split('.')
            .try_fold(object, |value, part| value.get(part))
            .filter(|value| !value.is_null())
    });
    Measurement::reported(field.and_then(Value::as_u64))
}

/// Read only the counters and the US dollar cost that the event names. Nothing
/// is derived: no total is split and no price is applied.
fn explicit_usage(event: &Value) -> TokenUsageTelemetry {
    let holder = [event, &event["result"]]
        .into_iter()
        .find(|holder| holder["usage"].is_object())
        .unwrap_or(event);
    let usage = &holder["usage"];
    let cost = [holder, usage].into_iter().find_map(|object| {
        ["total_cost_usd", "cost_usd"]
            .iter()
            .find_map(|name| object.get(name))
    });
    TokenUsageTelemetry {
        input_tokens: count(
            usage,
            &[
                "input_tokens",
                "prompt_tokens",
                "inputTokens",
                "promptTokens",
            ],
        ),
        output_tokens: count(
            usage,
            &[
                "output_tokens",
                "completion_tokens",
                "outputTokens",
                "completionTokens",
            ],
        ),
        cache_read_tokens: count(
            usage,
            &[
                "cached_input_tokens",
                "cache_read_input_tokens",
                "cache_read_tokens",
                "prompt_cache_hit_tokens",
                "cacheReadTokens",
                "input_tokens_details.cached_tokens",
                "prompt_tokens_details.cached_tokens",
            ],
        ),
        cache_write_tokens: count(
            usage,
            &[
                "cache_write_input_tokens",
                "cache_creation_input_tokens",
                "cache_write_tokens",
                "cacheWriteTokens",
            ],
        ),
        reasoning_output_tokens: count(
            usage,
            &[
                "reasoning_output_tokens",
                "reasoning_tokens",
                "reasoningTokens",
                "output_tokens_details.reasoning_tokens",
                "completion_tokens_details.reasoning_tokens",
            ],
        ),
        input_includes_cache_read: None,
        cache_ttl_label: None,
        cost_usd: Measurement::reported(
            cost.and_then(Value::as_f64)
                .filter(|cost| cost.is_finite() && *cost >= 0.0),
        ),
    }
}

impl TokenUsageTelemetry {
    fn is_reported(&self) -> bool {
        self.cost_usd.value().is_some()
            || [
                self.input_tokens,
                self.output_tokens,
                self.cache_read_tokens,
                self.cache_write_tokens,
                self.reasoning_output_tokens,
            ]
            .iter()
            .any(|tokens| tokens.value().is_some())
    }

    /// The sum of each field, unknown if any part does not have that field.
    fn total<'a>(parts: impl Iterator<Item = &'a Self> + Clone) -> Self {
        let tokens = |field: fn(&Self) -> Measurement<u64>| {
            sum(parts.clone().map(field), |a, b| a.checked_add(b))
        };
        let input_tokens = tokens(|u| u.input_tokens);
        Self {
            input_tokens,
            output_tokens: tokens(|u| u.output_tokens),
            cache_read_tokens: tokens(|u| u.cache_read_tokens),
            cache_write_tokens: tokens(|u| u.cache_write_tokens),
            reasoning_output_tokens: tokens(|u| u.reasoning_output_tokens),
            input_includes_cache_read: input_tokens
                .value()
                .and_then(|_| same(parts.clone().map(|u| u.input_includes_cache_read))),
            cache_ttl_label: same(parts.clone().map(|u| u.cache_ttl_label.clone())),
            cost_usd: sum(parts.map(|u| u.cost_usd), |a, b| {
                Some(a + b).filter(|sum: &f64| sum.is_finite())
            }),
        }
    }
}

/// Unknown for no parts, for an unknown part and for parts of unlike sources.
fn sum<T: Copy>(
    mut parts: impl Iterator<Item = Measurement<T>>,
    add: impl Fn(T, T) -> Option<T>,
) -> Measurement<T> {
    let Some(first) = parts.next() else {
        return Measurement::default();
    };
    parts
        .try_fold(first, |sum, next| {
            let value = add(sum.value?, next.value?)?;
            (sum.source == next.source).then(|| Measurement::from_source(Some(value), sum.source))
        })
        .unwrap_or_default()
}

fn same<T: PartialEq>(mut parts: impl Iterator<Item = Option<T>>) -> Option<T> {
    let first = parts.next()??;
    parts
        .all(|part| part.as_ref() == Some(&first))
        .then_some(first)
}

/// Usage from the events of one process of any vendor but Claude.
///
/// A final event holds the total, a dsh `step_end` one step. They are never
/// added to each other, and a repeated event counts once.
#[derive(Clone, Debug, Default)]
struct ExplicitEvents {
    model: Option<Label>,
    total: Option<TokenUsageTelemetry>,
    /// Two totals differ, so what each one covers is not known.
    totals_differ: bool,
    finished: bool,
    steps: BTreeMap<String, TokenUsageTelemetry>,
    /// Steps that cannot be told apart, so neither can a repeated one.
    steps_ambiguous: bool,
}

impl ExplicitEvents {
    const MAX_STEPS: usize = 10_000;

    /// `false` if the event carries no telemetry.
    fn observe(&mut self, vendor: Vendor, event: &Value) -> bool {
        let Some(kind) = event["type"].as_str().or_else(|| event["event"].as_str()) else {
            return false;
        };
        let last: &[&str] = match vendor {
            Vendor::Codex => &["turn.completed", "turn.failed"],
            Vendor::Dsh => &[
                "result",
                "final",
                "turn.completed",
                "turn.failed",
                "run.completed",
                "run.failed",
            ],
            Vendor::Claude | Vendor::Agy | Vendor::Mcode => &["result"],
        };
        let step = vendor == Vendor::Dsh
            && (kind == "step_end"
                || kind == "status"
                    && ["status", "event", "kind", "phase", "state", "subtype"]
                        .iter()
                        .any(|name| event[name] == "step_end"));
        let model = label(&event["model"]);
        let known = step || last.contains(&kind) || model.is_some();
        self.model = model.or_else(|| self.model.take());
        if step {
            self.observe_step(event);
        } else if last.contains(&kind) {
            self.finished = true;
            let usage = explicit_usage(event);
            if usage.is_reported() {
                self.totals_differ |= self.total.as_ref().is_some_and(|total| *total != usage);
                self.total = Some(usage);
            }
        }
        known
    }

    fn observe_step(&mut self, event: &Value) {
        let id = |names: &[&str]| {
            names.iter().find_map(|name| match &event[name] {
                Value::String(id) if id.len() <= 128 => Some(id.clone()),
                Value::Number(id) => Some(id.to_string()),
                _ => None,
            })
        };
        let step = id(&["stepId", "step_id", "id", "step"]);
        let turn = id(&["turnId", "turn_id", "turn"]).unwrap_or_default();
        // Two steps without an ID may be one step reported twice.
        self.steps_ambiguous |= !self.steps.is_empty()
            && (step.is_none() || self.steps.contains_key(""))
            || self.steps.len() >= Self::MAX_STEPS;
        if self.steps_ambiguous {
            return;
        }
        let key = step
            .map(|step| format!("{turn}/{step}"))
            .unwrap_or_default();
        let usage = explicit_usage(event);
        match self.steps.get(&key) {
            // An update and a retry look the same, but only a retry adds up.
            Some(earlier) => self.steps_ambiguous |= *earlier != usage,
            None => {
                self.steps.insert(key, usage);
            }
        }
    }

    fn usage(&self, vendor: Vendor, resumed: bool) -> (TokenUsageTelemetry, UsageCoverage) {
        let (mut usage, coverage) = match &self.total {
            // The total of a resumed thread may include its earlier turns.
            Some(total) if resumed || self.totals_differ => (total.clone(), UsageCoverage::Unknown),
            Some(total) => (total.clone(), UsageCoverage::Turn),
            None if self.steps_ambiguous => Default::default(),
            None => (
                TokenUsageTelemetry::total(self.steps.values()),
                if self.finished {
                    UsageCoverage::Turn
                } else {
                    UsageCoverage::PartialTurn
                },
            ),
        };
        if vendor == Vendor::Codex {
            usage.input_includes_cache_read = usage.input_tokens.value().map(|_| true);
        }
        if usage.is_reported() {
            (usage, coverage)
        } else {
            Default::default()
        }
    }
}

// ---------------------------------------------------------------------------
// One turn

/// Reads the output of one turn while it runs. It keeps numbers and labels
/// only, and no line can make it fail or panic.
#[derive(Clone, Debug)]
pub struct TelemetryObserver {
    vendor: Vendor,
    context: TelemetryContext,
    resumed: bool,
    claude: ClaudeEvents,
    explicit: ExplicitEvents,
    observed_at: Option<i64>,
    panicked: bool,
}

impl TelemetryObserver {
    /// `resumed` says that the process continues an earlier vendor thread.
    pub fn new(vendor: Vendor, context: TelemetryContext, resumed: bool) -> Self {
        Self {
            vendor,
            context,
            resumed,
            claude: ClaudeEvents::default(),
            explicit: ExplicitEvents::default(),
            observed_at: None,
            panicked: false,
        }
    }

    /// `at` is the time of reading in Unix milliseconds. The caller must leave
    /// out lines with credentials.
    pub fn observe_line(&mut self, line: &str, at: i64) {
        self.guarded(|this| {
            let Ok(event) = serde_json::from_str::<Value>(line) else {
                return;
            };
            let known = if this.vendor == Vendor::Claude {
                this.claude.observe(&event, &this.context, at)
            } else {
                this.explicit.observe(this.vendor, &event)
            };
            if known {
                this.observed_at = Some(at);
            }
        });
    }

    fn guarded(&mut self, observe: impl FnOnce(&mut Self)) {
        if !self.panicked && catch_unwind(AssertUnwindSafe(|| observe(self))).is_err() {
            self.panicked = true;
        }
    }

    /// What is known so far. `duration_ms` is the host's own measurement, or
    /// `None` if the host did not see the process end.
    pub fn snapshot(&self, duration_ms: Option<u64>) -> RunTelemetry {
        let mut telemetry = collect_telemetry_fail_open(&self.context, |context| {
            if self.panicked {
                return Err(TelemetryError::CollectorPanicked);
            }
            let mut telemetry = if self.vendor == Vendor::Claude {
                self.claude.telemetry(context)?
            } else {
                let mut telemetry = context.unmeasured();
                telemetry.invocation.effective_model = self.explicit.model.clone();
                (telemetry.usage, telemetry.usage_coverage) =
                    self.explicit.usage(self.vendor, self.resumed);
                telemetry
            };
            if !telemetry.usage.is_reported() {
                telemetry.collection_error = Some(TelemetryError::UsageNotReported);
            }
            Ok(telemetry)
        });
        telemetry.invocation.provider = enum_value(self.vendor)
            .ok()
            .and_then(|vendor| Label::new(&vendor));
        telemetry.duration_ms = Measurement::observed(duration_ms);
        telemetry.observed_at = self.observed_at;
        telemetry
    }
}

// ---------------------------------------------------------------------------
// Storage

/// Additive schema step, safe to run on every open.
pub(crate) fn upgrade(db: &Connection) -> StoreResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS run_usage_telemetry(
           run_id         TEXT NOT NULL REFERENCES runs(id),
           attempt_no     INTEGER NOT NULL CHECK (attempt_no > 0),
           turn_id        INTEGER NOT NULL REFERENCES turns(id),
           vendor         TEXT NOT NULL,
           event_key      TEXT NOT NULL,
           telemetry_json TEXT NOT NULL,
           recorded_at    TEXT NOT NULL,
           PRIMARY KEY(run_id, event_key));
         CREATE UNIQUE INDEX IF NOT EXISTS run_usage_telemetry_by_turn
           ON run_usage_telemetry(turn_id);",
    )?;
    Ok(())
}

/// The telemetry of one turn as it is stored.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TurnUsage {
    pub turn_id: i64,
    pub attempt_no: u32,
    pub vendor: Vendor,
    pub recorded_at: String,
    pub telemetry: RunTelemetry,
}

/// Every turn of a Run, oldest first, and their total.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RunUsage {
    pub turns: Vec<TurnUsage>,
    pub total: RunUsageTotal,
}

/// The sum over the Run. A field is unknown unless every turn reported it for
/// exactly that turn, so a known field is never too low.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RunUsageTotal {
    pub recorded_turns: usize,
    /// Turns that got a process but have no readable record: still running,
    /// older than this table, cut off by a host stop, or not storable.
    pub missing_turns: usize,
    /// Every turn is recorded with usage for exactly that turn. A single
    /// field can still be unknown.
    pub complete: bool,
    pub usage: TokenUsageTelemetry,
    pub duration_ms: Measurement<u64>,
}

impl RunUsageTotal {
    fn new(turns: &[TurnUsage], missing_turns: usize) -> Self {
        let parts = || turns.iter().map(|turn| &turn.telemetry);
        let complete = missing_turns == 0
            && !turns.is_empty()
            && parts().all(|t| t.usage_coverage == UsageCoverage::Turn);
        Self {
            recorded_turns: turns.len(),
            missing_turns,
            complete,
            usage: if complete {
                TokenUsageTelemetry::total(parts().map(|t| &t.usage))
            } else {
                TokenUsageTelemetry::default()
            },
            duration_ms: if missing_turns == 0 {
                sum(parts().map(|t| t.duration_ms), |a, b| a.checked_add(b))
            } else {
                Measurement::default()
            },
        }
    }
}

impl Store {
    /// Store the telemetry of one turn. The turn is the key, so recording it
    /// again replaces its row and never counts it twice.
    pub fn record_run_usage_telemetry(
        &self,
        run_id: &str,
        attempt_no: u32,
        turn_id: i64,
        vendor: Vendor,
        telemetry: &RunTelemetry,
    ) -> StoreResult<()> {
        let run_id = run_id.to_owned();
        let vendor = enum_value(vendor)?;
        let telemetry = serde_json::to_string(telemetry)?;
        self.write(move |db| {
            let known: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns t JOIN attempts a ON a.id=t.attempt_id
                   JOIN runs r ON r.id=t.run_id
                 WHERE t.id=?1 AND t.run_id=?2 AND a.run_id=?2 AND a.attempt_no=?3 AND r.vendor=?4)",
                params![turn_id, run_id, attempt_no, vendor],
                |r| r.get(0),
            )?;
            if !known {
                return Err(Error::NotFound);
            }
            db.execute(
                "INSERT INTO run_usage_telemetry(run_id,attempt_no,turn_id,vendor,event_key,telemetry_json,recorded_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(run_id,event_key) DO UPDATE SET
                    telemetry_json=excluded.telemetry_json,recorded_at=excluded.recorded_at",
                params![
                    run_id,
                    attempt_no,
                    turn_id,
                    vendor,
                    format!("turn:{turn_id}"),
                    telemetry,
                    now(db)?
                ],
            )?;
            Ok(())
        })
    }

    /// The telemetry of every turn of the Run. A row that cannot be read
    /// counts as missing, because the other rows are still true.
    pub fn run_usage_telemetry(&self, run_id: &str) -> StoreResult<RunUsage> {
        self.read(|db| {
            let mut query = db.prepare(
                "SELECT turn_id,attempt_no,vendor,recorded_at,telemetry_json
                 FROM run_usage_telemetry WHERE run_id=?1 ORDER BY turn_id",
            )?;
            let rows = query.query_map([run_id], |r| {
                let vendor = decode_enum(&r.get::<_, String>(2)?);
                let telemetry = serde_json::from_str(&r.get::<_, String>(4)?);
                let (turn_id, attempt_no, recorded_at) = (r.get(0)?, r.get(1)?, r.get(3)?);
                Ok(vendor
                    .ok()
                    .zip(telemetry.ok())
                    .map(|(vendor, telemetry)| TurnUsage {
                        turn_id,
                        attempt_no,
                        vendor,
                        recorded_at,
                        telemetry,
                    }))
            })?;
            let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            let unreadable = rows.iter().filter(|row| row.is_none()).count();
            let unrecorded: usize = db.query_row(
                "SELECT COUNT(*) FROM turns t
                 WHERE t.run_id=?1 AND t.phase='authorized' AND t.mode!='consult'
                   AND COALESCE(t.end_reason,'')!='never_started'
                   AND NOT EXISTS(SELECT 1 FROM run_usage_telemetry u WHERE u.turn_id=t.id)",
                [run_id],
                |r| r.get(0),
            )?;
            let turns: Vec<_> = rows.into_iter().flatten().collect();
            let total = RunUsageTotal::new(&turns, unreadable + unrecorded);
            Ok(RunUsage { turns, total })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_while_observing_stops_collection_and_nothing_else() {
        let mut observer =
            TelemetryObserver::new(Vendor::Codex, TelemetryContext::default(), false);
        let line = r#"{"type":"turn.completed","usage":{"input_tokens":3}}"#;
        observer.observe_line(line, 1);
        observer.guarded(|_| panic!("parser bug"));
        observer.observe_line(line, 2);
        let telemetry = observer.snapshot(Some(7));
        assert_eq!(
            telemetry.collection_error,
            Some(TelemetryError::CollectorPanicked)
        );
        // A half-read state is not reported, but the host's own clock still is.
        assert_eq!(telemetry.usage, TokenUsageTelemetry::default());
        assert_eq!(telemetry.duration_ms, Measurement::observed(Some(7)));
    }
}
