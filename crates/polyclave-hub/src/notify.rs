//! Pure private, self-hosted notification delivery (`ntfy` and UnifiedPush).
//! Strictly rejects public-internet / third-party IM cloud targets and sends
//! metadata-only wakeups (never conversation text, code, or secrets).
use crate::{Error, Result};
use polyclave_proto::{
    attention::{
        council_needs_attention, maintenance_needs_attention, pr_gate_needs_attention,
        run_needs_attention,
    },
    CouncilStatus, NotificationChannelDto, NotificationChannelKind,
    NotificationChannelTestResultDto, NotificationTestResultDto, PrGateStatus, RunStatus,
};
use polyclave_store::{Changes, Store};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::time::Duration;
use tokio::time::Instant;

pub mod manager_acceptance;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct NotificationMetadata {
    pub topic: String,
    pub entity_id: String,
    pub title: String,
    pub attention_count: usize,
    /// Journal sequence of the event. It stays the same when a wakeup is sent
    /// again, so a receiver can drop repeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<i64>,
}

impl NotificationMetadata {
    pub fn sanitized(
        topic: impl Into<String>,
        entity_id: impl Into<String>,
        title: impl Into<String>,
        attention_count: usize,
    ) -> Self {
        let clamp = |s: String, max: usize| -> String {
            let clean: String = s.chars().filter(|c| !c.is_control()).take(max).collect();
            clean
        };
        Self {
            topic: clamp(topic.into(), 48),
            entity_id: clamp(entity_id.into(), 64),
            title: clamp(title.into(), 120),
            attention_count,
            key: None,
        }
    }
}

fn is_private_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        // Tailscale / CGNAT 100.64.0.0/10
        || (o[0] == 100 && (64..=127).contains(&o[1]))
}

fn is_private_ipv6(ip: Ipv6Addr) -> bool {
    ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
}

/// Ensures the endpoint is loopback, RFC1918, Tailscale CGNAT/MagicDNS, or `.local`.
pub fn validate_private_endpoint(raw: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| Error::Policy)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::Policy);
    }
    let host = url.host_str().ok_or(Error::Policy)?;
    let normalized = host.trim_start_matches('[').trim_end_matches(']');
    if normalized.eq_ignore_ascii_case("localhost")
        || normalized.ends_with(".ts.net")
        || normalized.ends_with(".local")
    {
        return Ok(url);
    }
    if let Ok(ip) = normalized.parse::<IpAddr>() {
        let ok = match ip {
            IpAddr::V4(v4) => is_private_ipv4(v4),
            IpAddr::V6(v6) => is_private_ipv6(v6),
        };
        return if ok { Ok(url) } else { Err(Error::Policy) };
    }
    Err(Error::Policy)
}

/// Validation error returned when a notification channel violates policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NotificationChannelError {
    pub field: &'static str,
    pub message: String,
}

impl NotificationChannelError {
    fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for NotificationChannelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NotificationChannelError {}

/// Wire name for a notification channel kind.
pub fn notification_channel_kind_str(kind: NotificationChannelKind) -> &'static str {
    match kind {
        NotificationChannelKind::Ntfy => "ntfy",
        NotificationChannelKind::UnifiedPush => "unified_push",
    }
}

/// Validates a notification channel's `kind`, private `endpoint`, and (for `ntfy`)
/// its `topic` and same-origin target URL.
pub fn validate_notification_channel(
    kind: &str,
    endpoint: &str,
    topic: &str,
) -> std::result::Result<(NotificationChannelKind, reqwest::Url), NotificationChannelError> {
    let parsed_kind = match kind {
        "ntfy" => NotificationChannelKind::Ntfy,
        "unified_push" => NotificationChannelKind::UnifiedPush,
        _ => {
            return Err(NotificationChannelError::new(
                "kind",
                "Notification kind must be ntfy or unified_push",
            ));
        }
    };
    let base = validate_private_endpoint(endpoint).map_err(|_| {
        NotificationChannelError::new(
            "endpoint",
            "Notification endpoint must be private, loopback, or Tailscale",
        )
    })?;
    let target = match parsed_kind {
        NotificationChannelKind::Ntfy => ntfy_target_checked(base, topic)?,
        NotificationChannelKind::UnifiedPush => base,
    };
    Ok((parsed_kind, target))
}

// A stored ntfy topic is a name, not a URL reference. Reject invalid names
// rather than normalizing them into a different subscription.
fn ntfy_target_checked(
    mut base: reqwest::Url,
    topic: &str,
) -> std::result::Result<reqwest::Url, NotificationChannelError> {
    if !(1..=64).contains(&topic.len())
        || !topic
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(NotificationChannelError::new(
            "topic",
            "Notification topic must be 1-64 ASCII letters, digits, hyphens, or underscores",
        ));
    }
    let origin = base.origin(); // HTTP(S) scheme, host and effective port.
    base.path_segments_mut()
        .map_err(|_| {
            NotificationChannelError::new(
                "endpoint",
                "Notification endpoint cannot accept an ntfy topic path",
            )
        })?
        .pop_if_empty()
        .push(topic);
    let target = validate_private_endpoint(base.as_str()).map_err(|_| {
        NotificationChannelError::new(
            "endpoint",
            "Notification endpoint target must remain private, loopback, or Tailscale",
        )
    })?;
    if target.origin() != origin {
        return Err(NotificationChannelError::new(
            "endpoint",
            "Notification endpoint target must keep the same origin",
        ));
    }
    Ok(target)
}

#[cfg(test)]
fn ntfy_target(base: reqwest::Url, topic: &str) -> Result<reqwest::Url> {
    ntfy_target_checked(base, topic).map_err(|_| Error::Policy)
}

pub type NotifyFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

pub trait PrivateNotifier: Send + Sync {
    fn notify<'a>(
        &'a self,
        channel: &'a NotificationChannelDto,
        meta: &'a NotificationMetadata,
    ) -> NotifyFuture<'a>;
}

/// Limit for one send, and for all the sends to one channel in one tick.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

pub struct HttpPrivateNotifier {
    http: reqwest::Client,
}

impl HttpPrivateNotifier {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(SEND_TIMEOUT)
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self { http })
    }
}

impl PrivateNotifier for HttpPrivateNotifier {
    fn notify<'a>(
        &'a self,
        channel: &'a NotificationChannelDto,
        meta: &'a NotificationMetadata,
    ) -> NotifyFuture<'a> {
        Box::pin(async move {
            if !channel.enabled {
                return Ok(());
            }
            let (_, target) = validate_notification_channel(
                notification_channel_kind_str(channel.kind),
                &channel.endpoint,
                &channel.topic,
            )
            .map_err(|_| Error::Policy)?;
            // Keep a final check of the resolved target address right before sending.
            let target = validate_private_endpoint(target.as_str())?;
            let mut safe = NotificationMetadata::sanitized(
                meta.topic.clone(),
                meta.entity_id.clone(),
                meta.title.clone(),
                meta.attention_count,
            );
            safe.key = meta.key;
            let resp = self
                .http
                .post(target)
                .header("X-Polyclave-Wakeup", "1")
                .json(&safe)
                .send()
                .await
                .map_err(|_| Error::Transport)?;
            if !resp.status().is_success() {
                return Err(Error::Http {
                    status: resp.status().as_u16(),
                    detail: "private notifier rejected wakeup".into(),
                });
            }
            Ok(())
        })
    }
}

/// Maps high-attention `change_log` events to metadata-only wakeup notifications.
/// Never copies conversation text, diffs, code, or secrets.
pub fn classify_attention_change(
    topic: &str,
    entity_id: &str,
    payload: &serde_json::Value,
) -> Option<NotificationMetadata> {
    // A `pr_gate` observation carries `kind`, not `status`: the SCM observer
    // records what it saw on GitHub, and those kinds are exactly what needs a
    // look. Only the kind is used, never the summary text.
    if topic == "pr_gate" {
        if let Some(kind) = payload.get("kind").and_then(|v| v.as_str()) {
            let title = match kind {
                "ci_failure" => "A PR check failed",
                "merge_conflict" => "A PR has merge conflicts",
                "human_review" => "A reviewer left a pull-request review",
                _ => return None,
            };
            return Some(NotificationMetadata::sanitized(topic, entity_id, title, 1));
        }
    }
    let status_val = payload.get("status")?;
    let status = status_val.as_str()?;
    let title = match topic {
        "run" => {
            let parsed: RunStatus = serde_json::from_value(status_val.clone()).ok()?;
            run_needs_attention(parsed)?
        }
        "pr_gate" => {
            let parsed: PrGateStatus = serde_json::from_value(status_val.clone()).ok()?;
            pr_gate_needs_attention(parsed)?
        }
        "council" => {
            let parsed: CouncilStatus = serde_json::from_value(status_val.clone()).ok()?;
            council_needs_attention(parsed)?
        }
        "ticket" if status == "blocked_on_user" => "Ticket awaiting your input",
        // A maintenance notice. Channel changes on this topic carry no status.
        "notification" => maintenance_needs_attention(status)?,
        _ => return None,
    };
    Some(NotificationMetadata::sanitized(topic, entity_id, title, 1))
}

/// Maps a notification delivery error to a stable error class and readable message.
pub fn classify_notification_error(err: &Error) -> (&'static str, String) {
    match err {
        Error::Policy => (
            "policy_violation",
            "Notification channel failed validation".into(),
        ),
        Error::Transport => ("transport", "Could not reach notification endpoint".into()),
        Error::Http { status, .. } => (
            "http_error",
            format!("Notification endpoint returned HTTP {status}"),
        ),
        _ => ("delivery_failed", "Notification delivery failed".into()),
    }
}

/// Tests every enabled notification channel without stopping at the first failure.
/// Invalid saved channels are reported as `policy_violation` without deleting them.
pub async fn test_notification_channels(
    channels: &[NotificationChannelDto],
    notifier: &dyn PrivateNotifier,
) -> NotificationTestResultDto {
    let meta = NotificationMetadata::sanitized("test", "host", "Polyclave wakeup test", 0);
    let mut delivered = 0usize;
    let mut failed = 0usize;
    let mut results = Vec::new();
    for ch in channels.iter().filter(|c| c.enabled) {
        if let Err(err) = validate_notification_channel(
            notification_channel_kind_str(ch.kind),
            &ch.endpoint,
            &ch.topic,
        ) {
            failed += 1;
            results.push(NotificationChannelTestResultDto {
                id: ch.id.clone(),
                delivered: false,
                error_class: Some("policy_violation".into()),
                error: Some(err.message),
            });
            continue;
        }
        match notifier.notify(ch, &meta).await {
            Ok(()) => {
                delivered += 1;
                results.push(NotificationChannelTestResultDto {
                    id: ch.id.clone(),
                    delivered: true,
                    error_class: None,
                    error: None,
                });
            }
            Err(err) => {
                let (class, message) = classify_notification_error(&err);
                failed += 1;
                results.push(NotificationChannelTestResultDto {
                    id: ch.id.clone(),
                    delivered: false,
                    error_class: Some(class.into()),
                    error: Some(message),
                });
            }
        }
    }
    NotificationTestResultDto {
        delivered,
        failed,
        results,
    }
}

/// Trial values (D19), to be tuned from use. A rejected wakeup is sent again
/// after each of these delays in turn, five sends in all over about 13 minutes,
/// and is then recorded as failed.
const RETRY_DELAYS_SECS: [u64; 4] = [5, 30, 120, 600];

/// Sends each enabled channel the metadata-only wakeups after its stored
/// position, which moves past a wakeup only once the provider accepts it or it
/// is given up. Delivery may repeat. Channels take turns, and each gets at most
/// `SEND_TIMEOUT` per call, so a slow one delays the rest by no more than that.
///
/// Returns `(settled_cursor, delivered_count)`. No enabled channel has a wakeup
/// pending at or before the cursor.
pub async fn dispatch_pending_notifications(
    store: &Store,
    notifier: &dyn PrivateNotifier,
) -> Result<(i64, usize)> {
    // Read before the channel list: a channel added later starts at or after it.
    let mut settled: i64 = store
        .read(|db| {
            db.query_row("SELECT COALESCE(MAX(seq), 0) FROM change_log", [], |r| {
                r.get(0)
            })
            .map_err(Into::into)
        })
        .map_err(|_| Error::Store)?;
    let channels = store
        .list_notification_channels()
        .map_err(|_| Error::Store)?;
    let mut delivered = 0usize;
    for channel in channels.iter().filter(|c| c.enabled) {
        let position = dispatch_channel(store, notifier, &channel.id, &mut delivered).await;
        if let Some(position) = position.map_err(|_| Error::Store)? {
            settled = settled.min(position);
        }
    }
    Ok((settled, delivered))
}

/// Returns the channel's position, or `None` if it is disabled or removed.
async fn dispatch_channel(
    store: &Store,
    notifier: &dyn PrivateNotifier,
    id: &str,
    delivered: &mut usize,
) -> polyclave_store::Result<Option<i64>> {
    let Some(state) = store.notification_delivery(id)? else {
        return Ok(None);
    };
    let mut position = state.position;
    if !state.due {
        return Ok(Some(position));
    }
    let mut changes = store.changes(Some(position))?;
    if matches!(changes, Changes::ResyncRequired) {
        let Some(resume) = store.record_notification_gap(id, position)? else {
            return Ok(Some(position));
        };
        position = resume;
        changes = store.changes(Some(position))?;
    }
    let Changes::Events(events) = changes else {
        return Ok(Some(position));
    };
    let head = events.last().map_or(position, |e| e.seq);
    let deadline = Instant::now() + SEND_TIMEOUT;
    let mut first = true;
    for ev in events {
        let topic = serde_json::to_value(ev.topic)?;
        let Some(mut meta) = topic
            .as_str()
            .and_then(|topic| classify_attention_change(topic, &ev.entity_id, &ev.payload))
        else {
            continue;
        };
        meta.key = Some(ev.seq);
        // Read again before each send: an earlier one may have taken seconds.
        let Some(current) = store.notification_delivery(id)? else {
            return Ok(None);
        };
        if current.position != position {
            return Ok(Some(current.position));
        }
        // The first send has the whole timeout, so its outcome counts. A later
        // one that outlasts the tick is dropped, uncounted, and sent first next
        // time.
        let send = notifier.notify(&current.channel, &meta);
        let sent = if first {
            first = false;
            send.await
        } else if Instant::now() < deadline {
            match tokio::time::timeout_at(deadline, send).await {
                Ok(sent) => sent,
                Err(_) => return Ok(Some(position)),
            }
        } else {
            return Ok(Some(position));
        };
        match sent {
            Ok(()) => {
                *delivered += 1;
                if !store.advance_notification(&current.channel, position, ev.seq)? {
                    return Ok(Some(position));
                }
            }
            Err(err) => {
                // The stored attempts belong to `position + 1`. If that event
                // was deleted, this one starts at none.
                let used = if ev.seq == position + 1 {
                    current.attempts
                } else {
                    0
                };
                if let Some(&delay) = RETRY_DELAYS_SECS.get(used as usize) {
                    // Also settle the events before this one that need no wakeup.
                    let before = ev.seq - 1;
                    let held = store.delay_notification(
                        &current.channel,
                        position,
                        before,
                        used + 1,
                        delay,
                    )?;
                    return Ok(Some(if held { before } else { position }));
                }
                let (class, _) = classify_notification_error(&err);
                if !store.fail_notification(
                    &current.channel,
                    position,
                    ev.seq,
                    &meta.topic,
                    &meta.entity_id,
                    class,
                )? {
                    return Ok(Some(position));
                }
            }
        }
        position = ev.seq;
    }
    if head > position && store.advance_notification(&state.channel, position, head)? {
        position = head;
    }
    Ok(Some(position))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;

    #[test]
    fn observed_pr_gate_kinds_wake_the_phone_without_any_payload_text() {
        let summary = "PR #42 (org/repo) check 'ci/test' failed (Some(\"failure\")) at abc";
        for (kind, expected) in [
            ("ci_failure", "A PR check failed"),
            ("merge_conflict", "A PR has merge conflicts"),
            ("human_review", "A reviewer left a pull-request review"),
        ] {
            let payload = serde_json::json!({"kind": kind, "summary": summary});
            let meta = classify_attention_change("pr_gate", "gate-1", &payload).unwrap();
            assert_eq!(meta.title, expected);
            assert_eq!(meta.topic, "pr_gate");
            assert_eq!(meta.entity_id, "gate-1");
            assert!(!meta.title.contains("PR #42"), "no event text leaks out");
        }
        // A plain comment is not an attention event, and neither is an unknown kind.
        for payload in [
            serde_json::json!({"kind": "comment"}),
            serde_json::json!({"kind": "merged"}),
            serde_json::json!({}),
        ] {
            assert!(classify_attention_change("pr_gate", "gate-1", &payload).is_none());
        }
        // The status-based paths keep working.
        assert_eq!(
            classify_attention_change("run", "r1", &serde_json::json!({"status": "needs_review"}))
                .unwrap()
                .title,
            "Run needs review"
        );
    }

    #[test]
    fn rejects_public_endpoints_and_allows_private_tailscale() {
        for bad in [
            "https://api.telegram.org/bot123/sendMessage",
            "https://open.feishu.cn/open-apis/bot/v2/hook/abc",
            "https://ntfy.sh/polyclave",
            "http://8.8.8.8:8080",
            "ftp://127.0.0.1/topic",
        ] {
            assert!(matches!(validate_private_endpoint(bad), Err(Error::Policy)));
        }
        for good in [
            "http://127.0.0.1:8090",
            "http://localhost:8090/up",
            "http://100.64.10.2:8080",
            "https://macmini.tailnet.ts.net/ntfy",
            "http://192.168.1.20:8080",
        ] {
            assert!(validate_private_endpoint(good).is_ok());
        }
    }

    #[tokio::test]
    async fn delivers_metadata_only_to_ntfy_and_unified_push() {
        let seen = Arc::new(Mutex::new(Vec::<(String, NotificationMetadata)>::new()));
        let seen_ntfy = seen.clone();
        let seen_up = seen.clone();
        let app = Router::new()
            .route(
                "/polyclave",
                post(move |Json(m): Json<NotificationMetadata>| {
                    let s = seen_ntfy.clone();
                    async move {
                        s.lock().unwrap().push(("ntfy".into(), m));
                        "ok"
                    }
                }),
            )
            .route(
                "/up",
                post(move |Json(m): Json<NotificationMetadata>| {
                    let s = seen_up.clone();
                    async move {
                        s.lock().unwrap().push(("up".into(), m));
                        "ok"
                    }
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let notifier = HttpPrivateNotifier::new().unwrap();
        let meta = NotificationMetadata::sanitized("run", "r123", "Needs review", 2);
        let ntfy = NotificationChannelDto {
            id: "n1".into(),
            kind: NotificationChannelKind::Ntfy,
            label: "Local ntfy".into(),
            endpoint: format!("http://{addr}"),
            topic: "polyclave".into(),
            enabled: true,
            created_at: "2026-11-27T00:00:00Z".into(),
        };
        let up = NotificationChannelDto {
            id: "n2".into(),
            kind: NotificationChannelKind::UnifiedPush,
            label: "Local UP".into(),
            endpoint: format!("http://{addr}/up"),
            topic: "unused".into(),
            enabled: true,
            created_at: "2026-11-27T00:00:00Z".into(),
        };
        notifier.notify(&ntfy, &meta).await.unwrap();
        notifier.notify(&up, &meta).await.unwrap();
        let guard = seen.lock().unwrap();
        assert_eq!(guard.len(), 2);
        assert_eq!(guard[0].1.entity_id, "r123");
        assert_eq!(guard[1].1.attention_count, 2);
    }

    #[test]
    fn ntfy_accepts_only_one_topic_name_and_rechecks_the_private_target() {
        let prefix = "https://host.tailnet.ts.net:8443/team%20one/ntfy";
        let base = validate_private_endpoint(prefix).unwrap();
        let topic = "A".repeat(64);
        let target = ntfy_target(base.clone(), &topic).unwrap();
        assert_eq!(target.as_str(), format!("{prefix}/{topic}"));
        for invalid in [
            "",
            ".",
            "..",
            "two/topics",
            "two topics",
            "topic?",
            "topic#",
            &"a".repeat(65),
        ] {
            assert!(matches!(
                ntfy_target(base.clone(), invalid),
                Err(Error::Policy)
            ));
        }
        let public = reqwest::Url::parse("https://example.org/ntfy").unwrap();
        assert!(matches!(ntfy_target(public, "ops"), Err(Error::Policy)));
    }

    #[tokio::test]
    async fn ntfy_dispatch_keeps_the_prefix_and_skips_only_the_invalid_channel() {
        use axum::response::{IntoResponse, Redirect};

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let paths = Arc::new(Mutex::new(Vec::new()));
        let seen = paths.clone();
        let app = Router::new().fallback(move |uri: axum::http::Uri| {
            let seen = seen.clone();
            async move {
                seen.lock().unwrap().push(uri.path().to_owned());
                if uri.path() == "/service/ntfy/redirect" {
                    Redirect::temporary("/not-followed").into_response()
                } else {
                    "ok".into_response()
                }
            }
        });
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        for (base, topic) in [
            ("/service/ntfy", "ops_1-A"),
            ("/service/ntfy/", "alerts"),
            ("/service/ntfy/", "redirect"),
            // Stored channels can predate the single-segment check.
            ("/service/ntfy", "two/topics"),
        ] {
            store
                .upsert_notification_channel(polyclave_store::stage3::NewNotificationChannel {
                    id: None,
                    kind: NotificationChannelKind::Ntfy,
                    label: "Local".into(),
                    endpoint: format!("http://{addr}{base}"),
                    topic: topic.into(),
                    enabled: true,
                })
                .unwrap();
        }
        store
            .write(|db| {
                Store::append_change(
                    db,
                    polyclave_proto::ChangeTopic::Run,
                    "r100",
                    &serde_json::json!({"status": "needs_review"}),
                )
            })
            .unwrap();
        let notifier = HttpPrivateNotifier::new().unwrap();
        let (_, delivered) = dispatch_pending_notifications(&store, &notifier)
            .await
            .unwrap();
        server.abort();
        let mut seen = paths.lock().unwrap();
        seen.sort();
        assert_eq!(
            *seen,
            [
                "/service/ntfy/alerts",
                "/service/ntfy/ops_1-A",
                "/service/ntfy/redirect",
            ]
        );
        assert_eq!(delivered, 2);
    }

    #[test]
    fn classify_attention_change_only_emits_for_attention_states() {
        let secret_payload = serde_json::json!({
            "status": "needs_review",
            "instructions": "super secret prompt",
            "detail": "private diff"
        });
        let meta = classify_attention_change("run", "r999", &secret_payload).unwrap();
        assert_eq!(meta.topic, "run");
        assert_eq!(meta.entity_id, "r999");
        assert_eq!(meta.title, "Run needs review");

        assert!(classify_attention_change(
            "run",
            "r999",
            &serde_json::json!({"status": "running"})
        )
        .is_none());
        assert!(classify_attention_change(
            "message",
            "m1",
            &serde_json::json!({"status": "needs_review"})
        )
        .is_none());
        assert!(classify_attention_change(
            "council",
            "c1",
            &serde_json::json!({"status": "awaiting_user"})
        )
        .is_some());
        assert_eq!(
            classify_attention_change(
                "pr_gate",
                "g1",
                &serde_json::json!({"status": "awaiting_human_approval"})
            )
            .unwrap()
            .title,
            "PR gate awaiting your approval"
        );
        assert_eq!(
            classify_attention_change("pr_gate", "g2", &serde_json::json!({"status": "escalated"}))
                .unwrap()
                .title,
            "PR gate escalated for human review"
        );
        assert!(classify_attention_change(
            "pr_gate",
            "g3",
            &serde_json::json!({"status": "auto_merge_armed"})
        )
        .is_none());
    }

    #[tokio::test]
    async fn dispatch_pending_notifications_advances_cursor_and_sends_metadata_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        let seen = Arc::new(Mutex::new(Vec::<NotificationMetadata>::new()));
        let seen_c = seen.clone();
        let app = Router::new().route(
            "/poly",
            post(move |Json(m): Json<NotificationMetadata>| {
                let s = seen_c.clone();
                async move {
                    s.lock().unwrap().push(m);
                    "ok"
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        store
            .upsert_notification_channel(polyclave_store::stage3::NewNotificationChannel {
                id: None,
                kind: NotificationChannelKind::Ntfy,
                label: "Local".into(),
                endpoint: format!("http://{addr}"),
                topic: "poly".into(),
                enabled: true,
            })
            .unwrap();
        store
            .write(|db| {
                Store::append_change(
                    db,
                    polyclave_proto::ChangeTopic::Run,
                    "r777",
                    &serde_json::json!({"status": "needs_review", "text": "secret"}),
                )
            })
            .unwrap();

        let notifier = HttpPrivateNotifier::new().unwrap();
        let (cursor, delivered) = dispatch_pending_notifications(&store, &notifier)
            .await
            .unwrap();
        assert_eq!(delivered, 1);
        assert!(cursor > 0);
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert_eq!(seen.lock().unwrap()[0].entity_id, "r777");

        // Second tick at the updated cursor does not re-send.
        let (cursor2, delivered2) = dispatch_pending_notifications(&store, &notifier)
            .await
            .unwrap();
        assert_eq!(cursor2, cursor);
        assert_eq!(delivered2, 0);
    }

    #[test]
    fn validate_notification_channel_names_the_failing_field() {
        let bad_kind =
            validate_notification_channel("telegram", "http://127.0.0.1:8080", "ops").unwrap_err();
        assert_eq!(bad_kind.field, "kind");
        assert!(bad_kind.message.contains("kind"));

        let bad_ep = validate_notification_channel("ntfy", "https://ntfy.sh", "ops").unwrap_err();
        assert_eq!(bad_ep.field, "endpoint");
        assert!(bad_ep.message.contains("endpoint"));

        let bad_topic =
            validate_notification_channel("ntfy", "http://127.0.0.1:8080", "two/topics")
                .unwrap_err();
        assert_eq!(bad_topic.field, "topic");
        assert!(bad_topic.message.contains("topic"));

        let (kind, target) =
            validate_notification_channel("ntfy", "http://127.0.0.1:8080/prefix/", "ops_1")
                .unwrap();
        assert_eq!(kind, NotificationChannelKind::Ntfy);
        assert_eq!(target.as_str(), "http://127.0.0.1:8080/prefix/ops_1");

        // UnifiedPush does not enforce the ntfy topic syntax rule.
        let (up_kind, up_target) =
            validate_notification_channel("unified_push", "http://127.0.0.1:8080/up", "a/b")
                .unwrap();
        assert_eq!(up_kind, NotificationChannelKind::UnifiedPush);
        assert_eq!(up_target.as_str(), "http://127.0.0.1:8080/up");
    }

    #[tokio::test]
    async fn test_notification_channels_covers_every_enabled_channel() {
        struct ScriptedNotifier {
            calls: Arc<Mutex<Vec<String>>>,
        }
        impl PrivateNotifier for ScriptedNotifier {
            fn notify<'a>(
                &'a self,
                channel: &'a NotificationChannelDto,
                _meta: &'a NotificationMetadata,
            ) -> NotifyFuture<'a> {
                Box::pin(async move {
                    self.calls.lock().unwrap().push(channel.id.clone());
                    match channel.id.as_str() {
                        "c-unreachable" => Err(Error::Transport),
                        "c-http" => Err(Error::Http {
                            status: 503,
                            detail: "down".into(),
                        }),
                        _ => Ok(()),
                    }
                })
            }
        }
        let mk = |id: &str, endpoint: &str, topic: &str, enabled: bool| NotificationChannelDto {
            id: id.into(),
            kind: NotificationChannelKind::Ntfy,
            label: id.into(),
            endpoint: endpoint.into(),
            topic: topic.into(),
            enabled,
            created_at: "2026-12-19T00:00:00Z".into(),
        };
        let channels = vec![
            mk("c-ok-1", "http://127.0.0.1:8080", "ok1", true),
            mk("c-invalid", "http://127.0.0.1:8080", "bad/topic", true),
            mk("c-unreachable", "http://127.0.0.1:8080", "mid", true),
            mk("c-disabled", "http://127.0.0.1:8080", "bad/topic", false),
            mk("c-http", "http://127.0.0.1:8080", "srv", true),
            mk("c-ok-2", "http://127.0.0.1:8080", "ok2", true),
        ];
        let calls = Arc::new(Mutex::new(Vec::new()));
        let notifier = ScriptedNotifier {
            calls: calls.clone(),
        };
        let report = test_notification_channels(&channels, &notifier).await;
        assert_eq!(report.delivered, 2);
        assert_eq!(report.failed, 3);
        assert_eq!(report.results.len(), 5);
        assert_eq!(report.results[0].id, "c-ok-1");
        assert!(report.results[0].delivered);
        assert_eq!(report.results[1].id, "c-invalid");
        assert!(!report.results[1].delivered);
        assert_eq!(
            report.results[1].error_class.as_deref(),
            Some("policy_violation")
        );
        assert!(report.results[1]
            .error
            .as_deref()
            .unwrap()
            .contains("topic"));
        assert_eq!(report.results[2].id, "c-unreachable");
        assert_eq!(report.results[2].error_class.as_deref(), Some("transport"));
        assert_eq!(report.results[3].id, "c-http");
        assert_eq!(report.results[3].error_class.as_deref(), Some("http_error"));
        assert_eq!(report.results[4].id, "c-ok-2");
        assert!(report.results[4].delivered);
        // Invalid and disabled channels were never sent to the notifier.
        assert_eq!(
            *calls.lock().unwrap(),
            ["c-ok-1", "c-unreachable", "c-http", "c-ok-2"]
        );
    }

    /// Stands in for the provider: rejects the listed entities, records sends.
    #[derive(Default)]
    struct FakeProvider {
        reject: Mutex<Vec<&'static str>>,
        sent: Mutex<Vec<(String, Option<i64>)>>,
    }

    impl PrivateNotifier for FakeProvider {
        fn notify<'a>(
            &'a self,
            _channel: &'a NotificationChannelDto,
            meta: &'a NotificationMetadata,
        ) -> NotifyFuture<'a> {
            Box::pin(async move {
                let entity = meta.entity_id.clone();
                self.sent.lock().unwrap().push((entity.clone(), meta.key));
                if self.reject.lock().unwrap().contains(&entity.as_str()) {
                    return Err(Error::Transport);
                }
                Ok(())
            })
        }
    }

    impl FakeProvider {
        fn take(&self) -> Vec<String> {
            let mut sent = self.sent.lock().unwrap();
            sent.drain(..).map(|(entity, _)| entity).collect()
        }
    }

    fn channel(store: &Store, id: &str, endpoint: &str, enabled: bool) {
        store
            .upsert_notification_channel(polyclave_store::stage3::NewNotificationChannel {
                id: Some(id.into()),
                kind: NotificationChannelKind::Ntfy,
                label: "Local".into(),
                endpoint: endpoint.into(),
                topic: "poly".into(),
                enabled,
            })
            .unwrap();
    }

    fn attention(store: &Store, entity: &'static str) -> i64 {
        store
            .write(move |db| {
                Store::append_change(
                    db,
                    polyclave_proto::ChangeTopic::Run,
                    entity,
                    &serde_json::json!({"status": "needs_review", "text": "secret"}),
                )
            })
            .unwrap()
    }

    fn end_backoff(store: &Store) {
        store
            .write(|db| {
                db.execute_batch(
                    "UPDATE notification_channels SET retry_at='2000-01-01T00:00:00.000Z'
                     WHERE retry_at IS NOT NULL",
                )?;
                Ok(())
            })
            .unwrap();
    }

    /// One daemon tick, keeping the returned cursor.
    async fn tick(store: &Store, provider: &dyn PrivateNotifier, cursor: &mut i64) {
        *cursor = dispatch_pending_notifications(store, provider)
            .await
            .unwrap()
            .0;
    }

    const ENDPOINT: &str = "http://127.0.0.1:9";

    #[tokio::test]
    async fn rejected_wakeup_is_sent_again_after_backoff_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notify.sqlite");
        let store = Store::open(&path).unwrap();
        channel(&store, "a", ENDPOINT, true);
        channel(&store, "b", ENDPOINT, true);
        let seq = attention(&store, "r1");
        let provider = FakeProvider::default();
        provider.reject.lock().unwrap().push("r1");
        let mut cursor = 0;
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["r1", "r1"]);
        assert!(cursor < seq, "an unaccepted event is not settled");
        drop(store);

        let store = Store::open(&path).unwrap();
        provider.reject.lock().unwrap().clear();
        tick(&store, &provider, &mut cursor).await;
        assert!(provider.take().is_empty(), "the backoff survives a restart");
        end_backoff(&store);
        tick(&store, &provider, &mut cursor).await;
        let sent: Vec<_> = provider.sent.lock().unwrap().drain(..).collect();
        assert_eq!(sent, vec![("r1".to_string(), Some(seq)); 2]);
        tick(&store, &provider, &mut cursor).await;
        assert!(provider.take().is_empty());
        assert!(store.notification_failures("a").unwrap().is_empty());
    }

    #[tokio::test]
    async fn given_up_wakeup_is_recorded_and_later_events_go_on() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        channel(&store, "a", ENDPOINT, true);
        let bad = attention(&store, "bad");
        attention(&store, "good");
        let provider = FakeProvider::default();
        provider.reject.lock().unwrap().push("bad");
        let mut cursor = 0;
        for _ in 0..RETRY_DELAYS_SECS.len() {
            tick(&store, &provider, &mut cursor).await;
            assert_eq!(provider.take(), ["bad"]);
            end_backoff(&store);
        }
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["bad", "good"]);
        let failures = store.notification_failures("a").unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].seq, bad);
        assert_eq!(failures[0].entity_id, "bad");
        assert_eq!(failures[0].error_class, "transport");
        store.delete_notification_channel("a").unwrap();
        assert!(store.notification_failures("a").unwrap().is_empty());
    }

    #[tokio::test]
    async fn trimmed_journal_is_reported_and_what_is_left_is_delivered() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        channel(&store, "a", ENDPOINT, true);
        let lost = attention(&store, "lost");
        attention(&store, "kept");
        store
            .write(move |db| {
                db.execute_batch(&format!("DELETE FROM change_log WHERE seq <= {lost}"))?;
                Ok(())
            })
            .unwrap();
        let provider = FakeProvider::default();
        let mut cursor = 0;
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["kept"]);
        let failures = store.notification_failures("a").unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].error_class, "journal_gap");
    }

    #[tokio::test]
    async fn new_disabled_reenabled_and_removed_channels_are_not_flooded() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        let provider = FakeProvider::default();
        let mut cursor = 0;
        attention(&store, "before-creation");
        channel(&store, "a", ENDPOINT, true);
        attention(&store, "first");
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["first"]);

        channel(&store, "a", ENDPOINT, false);
        attention(&store, "while-disabled");
        tick(&store, &provider, &mut cursor).await;
        assert!(provider.take().is_empty());
        channel(&store, "a", ENDPOINT, true);
        attention(&store, "after");
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["after"]);

        store.delete_notification_channel("a").unwrap();
        attention(&store, "after-removal");
        tick(&store, &provider, &mut cursor).await;
        assert!(provider.take().is_empty());
    }

    #[tokio::test]
    async fn channel_added_by_an_older_binary_starts_at_the_journal_head() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notify.sqlite");
        let store = Store::open(&path).unwrap();
        let lost = attention(&store, "lost");
        attention(&store, "retained");
        // The insert of a binary without the progress columns, on a trimmed journal.
        store
            .write(move |db| {
                db.execute_batch(&format!(
                    "DELETE FROM change_log WHERE seq <= {lost};
                     INSERT INTO notification_channels
                       (id, kind, label, endpoint, topic, enabled, created_at)
                     VALUES ('old','ntfy','Local','{ENDPOINT}','poly',1,'now');"
                ))?;
                Ok(())
            })
            .unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        let provider = FakeProvider::default();
        let mut cursor = 0;
        tick(&store, &provider, &mut cursor).await;
        assert!(provider.take().is_empty());
        assert!(store.notification_failures("old").unwrap().is_empty());
        attention(&store, "after");
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["after"]);
    }

    /// Channel `slow` accepts one wakeup and never answers another.
    #[derive(Default)]
    struct StallingProvider(Mutex<Vec<(String, String)>>);

    impl PrivateNotifier for StallingProvider {
        fn notify<'a>(
            &'a self,
            channel: &'a NotificationChannelDto,
            meta: &'a NotificationMetadata,
        ) -> NotifyFuture<'a> {
            Box::pin(async move {
                let stall = {
                    let mut sent = self.0.lock().unwrap();
                    let stall = channel.id == "slow" && sent.iter().any(|(id, _)| id == "slow");
                    sent.push((channel.id.clone(), meta.entity_id.clone()));
                    stall
                };
                if stall {
                    std::future::pending::<()>().await;
                }
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn stalled_channel_gives_up_its_turn_after_the_send_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        // Channels are served newest first, so `slow` goes before `ok`.
        channel(&store, "ok", ENDPOINT, true);
        channel(&store, "slow", ENDPOINT, true);
        let first = attention(&store, "r1");
        attention(&store, "r2");
        let provider = StallingProvider::default();
        let (_, delivered) = tokio::time::timeout(
            SEND_TIMEOUT * 4,
            dispatch_pending_notifications(&store, &provider),
        )
        .await
        .expect("the stalled channel held the others back")
        .unwrap();
        assert_eq!(delivered, 3);
        let sent = provider.0.lock().unwrap().clone();
        let expected = [("slow", "r1"), ("slow", "r2"), ("ok", "r1"), ("ok", "r2")];
        assert_eq!(
            sent,
            expected.map(|(id, entity)| (id.to_owned(), entity.to_owned()))
        );
        let slow = store.notification_delivery("slow").unwrap().unwrap();
        assert_eq!((slow.position, slow.attempts, slow.due), (first, 0, true));
    }

    #[tokio::test]
    async fn receiver_that_fails_first_gets_the_event_with_the_same_key() {
        use axum::http::StatusCode;

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        let seen = Arc::new(Mutex::new(Vec::<NotificationMetadata>::new()));
        let seen_c = seen.clone();
        let app = Router::new().route(
            "/poly",
            post(move |Json(m): Json<NotificationMetadata>| {
                let seen = seen_c.clone();
                async move {
                    let mut seen = seen.lock().unwrap();
                    seen.push(m);
                    if seen.len() == 1 {
                        StatusCode::SERVICE_UNAVAILABLE
                    } else {
                        StatusCode::OK
                    }
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        channel(&store, "a", &format!("http://{addr}"), true);
        let seq = attention(&store, "r1");
        let notifier = HttpPrivateNotifier::new().unwrap();
        let mut cursor = 0;
        tick(&store, &notifier, &mut cursor).await;
        end_backoff(&store);
        tick(&store, &notifier, &mut cursor).await;
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|m| m.key == Some(seq)));
    }

    fn empty_journal(store: &Store) {
        store
            .write(|db| {
                db.execute_batch("DELETE FROM change_log")?;
                Ok(())
            })
            .unwrap();
    }

    #[tokio::test]
    async fn emptied_journal_reports_one_gap_and_skips_nothing_after_it() {
        for restart in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("notify.sqlite");
            let mut store = Store::open(&path).unwrap();
            channel(&store, "a", ENDPOINT, true);
            attention(&store, "lost");
            empty_journal(&store);
            let provider = FakeProvider::default();
            let mut cursor = 0;
            tick(&store, &provider, &mut cursor).await;
            tick(&store, &provider, &mut cursor).await;
            attention(&store, "after");
            if restart {
                drop(store);
                store = Store::open(&path).unwrap();
            }
            tick(&store, &provider, &mut cursor).await;
            assert_eq!(provider.take(), ["after"], "restart: {restart}");
            let failures = store.notification_failures("a").unwrap();
            assert_eq!(failures.len(), 1, "restart: {restart}");
            assert_eq!(failures[0].error_class, "journal_gap");
        }
    }

    #[tokio::test]
    async fn migration_on_an_emptied_journal_keeps_later_events() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notify.sqlite");
        let store = Store::open(&path).unwrap();
        channel(&store, "a", ENDPOINT, true);
        store
            .write(|db| {
                db.execute_batch(
                    "ALTER TABLE notification_channels DROP COLUMN position;
                     ALTER TABLE notification_channels DROP COLUMN attempts;
                     ALTER TABLE notification_channels DROP COLUMN retry_at;
                     DELETE FROM change_log;",
                )?;
                Ok(())
            })
            .unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        attention(&store, "after");
        drop(store);

        let store = Store::open(&path).unwrap();
        let provider = FakeProvider::default();
        let mut cursor = 0;
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["after"]);
        assert!(store.notification_failures("a").unwrap().is_empty());
    }

    const NEW_ENDPOINT: &str = "http://127.0.0.1:10";

    #[tokio::test]
    async fn only_a_new_target_clears_the_backoff() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        channel(&store, "a", ENDPOINT, true);
        attention(&store, "r1");
        let provider = FakeProvider::default();
        provider.reject.lock().unwrap().push("r1");
        let mut cursor = 0;
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["r1"]);
        provider.reject.lock().unwrap().clear();

        store
            .upsert_notification_channel(polyclave_store::stage3::NewNotificationChannel {
                id: Some("a".into()),
                kind: NotificationChannelKind::Ntfy,
                label: "Renamed".into(),
                endpoint: ENDPOINT.into(),
                topic: "poly".into(),
                enabled: true,
            })
            .unwrap();
        let state = store.notification_delivery("a").unwrap().unwrap();
        assert_eq!((state.attempts, state.due), (1, false));

        channel(&store, "a", NEW_ENDPOINT, true);
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["r1"]);
    }

    /// Moves the channel to another endpoint while a send to the old one is in
    /// flight, then answers that send.
    struct MovingProvider<'a> {
        store: &'a Store,
        accept: bool,
        sent: Mutex<Vec<String>>,
    }

    impl PrivateNotifier for MovingProvider<'_> {
        fn notify<'a>(
            &'a self,
            target: &'a NotificationChannelDto,
            _meta: &'a NotificationMetadata,
        ) -> NotifyFuture<'a> {
            Box::pin(async move {
                self.sent.lock().unwrap().push(target.endpoint.clone());
                if target.endpoint != ENDPOINT {
                    return Ok(());
                }
                channel(self.store, "a", NEW_ENDPOINT, true);
                if self.accept {
                    Ok(())
                } else {
                    Err(Error::Transport)
                }
            })
        }
    }

    #[tokio::test]
    async fn send_in_flight_to_the_old_target_does_not_count_against_the_new_one() {
        // A first rejection, the last one before giving up, and an acceptance.
        for (attempts, accept) in [(0, false), (4, false), (0, true)] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
            channel(&store, "a", ENDPOINT, true);
            attention(&store, "r1");
            store
                .write(move |db| {
                    db.execute("UPDATE notification_channels SET attempts=?1", [attempts])?;
                    Ok(())
                })
                .unwrap();
            let provider = MovingProvider {
                store: &store,
                accept,
                sent: Mutex::default(),
            };
            let mut cursor = 0;
            tick(&store, &provider, &mut cursor).await;
            let state = store.notification_delivery("a").unwrap().unwrap();
            assert_eq!(
                (state.attempts, state.due),
                (0, true),
                "{attempts} {accept}"
            );
            tick(&store, &provider, &mut cursor).await;
            assert_eq!(
                *provider.sent.lock().unwrap(),
                [ENDPOINT, NEW_ENDPOINT],
                "{attempts} {accept}"
            );
            assert!(store.notification_failures("a").unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn next_event_does_not_inherit_the_attempts_of_a_deleted_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notify.sqlite")).unwrap();
        channel(&store, "a", ENDPOINT, true);
        let deleted = attention(&store, "r1");
        let provider = FakeProvider::default();
        provider.reject.lock().unwrap().extend(["r1", "r2"]);
        let mut cursor = 0;
        tick(&store, &provider, &mut cursor).await;
        // What a project deletion does to the pending event.
        store
            .write(move |db| {
                db.execute("DELETE FROM change_log WHERE seq=?1", [deleted])?;
                Ok(())
            })
            .unwrap();
        attention(&store, "r2");
        end_backoff(&store);
        tick(&store, &provider, &mut cursor).await;
        assert_eq!(provider.take(), ["r1", "r2"]);
        let state = store.notification_delivery("a").unwrap().unwrap();
        assert_eq!(state.attempts, 1);
    }
}
