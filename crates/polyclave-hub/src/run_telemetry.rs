//! Usage and subscription quota telemetry for one Run Attempt.
//!
//! Everything here is a pure function of output the host already has. It starts
//! no process, makes no request and calls no model. The structures fit any
//! provider; the parsers read Claude Code's own output.
//!
//! A value the vendor did not report stays unknown and is never a zero. No plan
//! or speed multiplier is applied. Text fields accept only short identifiers and
//! refuse known credential forms and email addresses.

use serde::{Deserialize, Serialize};
use serde_json::Value;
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
    /// Input that was neither read from nor written to the cache.
    pub input_tokens: Measurement<u64>,
    pub output_tokens: Measurement<u64>,
    pub cache_read_tokens: Measurement<u64>,
    pub cache_write_tokens: Measurement<u64>,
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
    #[error("the telemetry source could not be read")]
    SourceUnavailable,
    #[error("the telemetry collector panicked")]
    CollectorPanicked,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct RunTelemetry {
    pub run_id: Option<Label>,
    pub attempt_no: Option<u32>,
    pub invocation: InvocationTelemetry,
    pub usage: TokenUsageTelemetry,
    pub quota: QuotaTelemetry,
    /// Set when collection failed, in which case the measurements are unknown.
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

    let mut init = None;
    let mut answered_by = None;
    let mut results = Vec::new();
    let mut quota: Option<SubscriptionQuotaSnapshot> = None;
    for event in &events {
        match event["type"].as_str() {
            Some("system") if event["subtype"] == "init" => init = Some(event),
            // A subagent may use another model. The CLI's own notices have a
            // placeholder name, which is not a label.
            Some("assistant") if event["parent_tool_use_id"].is_null() => {
                answered_by = label(&event["message"]["model"]).or(answered_by);
            }
            Some("result") => results.push(event),
            Some("rate_limit_event") => quota
                .get_or_insert_with(|| {
                    SubscriptionQuotaSnapshot::new(
                        context.collected_at,
                        context.concurrent_run_ids.as_deref(),
                    )
                })
                .apply_claude_rate_limit(&event["rate_limit_info"]),
            _ => {}
        }
    }
    if init.is_none() && answered_by.is_none() && results.is_empty() && quota.is_none() {
        return Err(TelemetryError::NoClaudeEvent);
    }

    let result = results.last().copied().unwrap_or(&Value::Null);
    let init = init.unwrap_or(&Value::Null);
    let mut telemetry = context.unmeasured();
    let invocation = &mut telemetry.invocation;
    invocation.provider = Label::new("claude");
    invocation.agent_client_name = Label::new("claude-code");
    invocation.agent_client_version = label(&init["claude_code_version"]);
    invocation.effective_model = answered_by
        .or_else(|| only_model(result))
        .or_else(|| label(&init["model"]));
    invocation.effective_fast_mode =
        fast_mode(&result["fast_mode_state"]).or_else(|| fast_mode(&init["fast_mode_state"]));
    telemetry.usage = claude_usage(result, results.len());
    telemetry.quota.post_run = quota;
    Ok(telemetry)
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
    TokenUsageTelemetry {
        input_tokens: tokens("input_tokens", "inputTokens"),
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
