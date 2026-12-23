pub mod stage_budget;

use polyclave_store::Store;
use serde_json::{json, Value};
use std::{
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, sync::Mutex};

#[derive(Clone, Default)]
struct Quota {
    five_hour: Option<f64>,
    weekly: Option<f64>,
    balance: Option<f64>,
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n: &f64| n.is_finite())
}
fn parse_balance(v: &Value) -> Option<f64> {
    let a = v.get("balance_infos")?.as_array()?;
    let entry = a
        .iter()
        .find(|x| x["currency"] == "CNY")
        .or_else(|| a.first())?;
    number(&entry["total_balance"]).filter(|v| *v >= 0.0)
}
fn parse_quotas(v: &Value) -> Quota {
    fn window(s: &str) -> Option<&'static str> {
        let s = s.to_lowercase().replace(['_', '-', ' '], "");
        if s.contains("fivehour") || s.contains("5hour") || s.contains("5h") {
            Some("five")
        } else if s.contains("week") || s.contains("sevenday") || s.contains("7d") {
            Some("week")
        } else {
            None
        }
    }
    fn set(q: &mut Quota, w: Option<&str>, n: f64) {
        if (0.0..=100.0).contains(&n) {
            match w {
                Some("five") => q.five_hour = Some(n),
                Some("week") => q.weekly = Some(n),
                _ => (),
            }
        }
    }
    fn visit(v: &Value, context: Option<&str>, q: &mut Quota) {
        match v {
            Value::Object(m) => {
                let name = ["name", "label", "window", "period", "type"]
                    .iter()
                    .filter_map(|k| m.get(*k).and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase();
                let own = window(&name).or(context);
                if let Some(limit) = m.get("limit").and_then(number).filter(|n| *n > 0.0) {
                    if let Some(used) = m.get("used").and_then(number) {
                        set(q, own, used / limit * 100.0);
                    } else if let Some(remaining) = m.get("remaining").and_then(number) {
                        set(q, own, 100.0 - remaining / limit * 100.0);
                    }
                }
                for (key, val) in m {
                    let k = key.to_lowercase();
                    let w = window(&k).or(own);
                    let n = number(val).and_then(|n| {
                        if k.contains("percent") || k.contains("utilization") {
                            Some(n)
                        } else if k.contains("fraction") {
                            Some(n * 100.0)
                        } else {
                            None
                        }
                    });
                    if let (Some(w), Some(n)) = (w, n) {
                        let used = if k.contains("remaining") {
                            Some(100.0 - n)
                        } else if k.contains("used") || k.contains("utilization") {
                            Some(n)
                        } else {
                            None
                        };
                        if let Some(used) = used.filter(|x| (0.0..=100.0).contains(x)) {
                            set(q, Some(w), used);
                        }
                    }
                    visit(val, w, q);
                }
            }
            Value::Array(a) => {
                for x in a {
                    visit(x, context, q);
                }
            }
            _ => (),
        }
    }
    let mut q = Quota::default();
    visit(v, None, &mut q);
    q
}
fn merge(mut rows: Vec<Value>, quotas: Vec<(&str, Quota)>) -> Vec<Value> {
    for (vendor, q) in quotas {
        if q.five_hour.is_none() && q.weekly.is_none() && q.balance.is_none() {
            continue;
        }
        let index = rows.iter().position(|r| r["vendor"] == vendor).unwrap_or_else(|| { rows.push(json!({"vendor": vendor, "tokens": 0, "cost": null, "context": null, "turns": 0})); rows.len()-1 });
        if let Some(obj) = rows[index].as_object_mut() {
            if let Some(n) = q.five_hour {
                obj.insert("five_hour".into(), json!(n));
            }
            if let Some(n) = q.weekly {
                obj.insert("weekly".into(), json!(n));
            }
            if let Some(n) = q.balance {
                obj.insert("balance".into(), json!(n));
            }
        }
    }
    rows
}

#[derive(Clone)]
pub struct UsageCollector {
    cache: Arc<Mutex<Option<CachedUsage>>>,
    client: Option<reqwest::Client>,
}
impl Default for UsageCollector {
    fn default() -> Self {
        Self {
            cache: Arc::default(),
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(5))
                .build()
                .ok(),
        }
    }
}
type CachedUsage = (Instant, Vec<(&'static str, Quota)>);
fn expired(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) >= Duration::from_secs(60)
}
impl UsageCollector {
    pub async fn merge(&self, store: Store, rows: Vec<Value>) -> Vec<Value> {
        self.merge_with(rows, Duration::from_secs(6), || async move {
            let (agy, deepseek, codex, claude) = tokio::join!(
                probe_cli("agy"),
                probe_deepseek(store, self.client.as_ref()),
                probe_cli("codex"),
                probe_cli("claude")
            );
            vec![
                ("Antigravity", agy),
                ("DeepSeek", deepseek),
                ("Codex", codex),
                ("Claude", claude),
            ]
        })
        .await
    }
    async fn merge_with<F, Fut>(&self, rows: Vec<Value>, timeout: Duration, probe: F) -> Vec<Value>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Vec<(&'static str, Quota)>>,
    {
        let mut cache = self.cache.lock().await;
        if cache
            .as_ref()
            .is_none_or(|(at, _)| expired(*at, Instant::now()))
        {
            let quotas = tokio::time::timeout(timeout, probe())
                .await
                .unwrap_or_default();
            *cache = Some((Instant::now(), quotas));
        }
        merge(
            rows,
            cache.as_ref().map(|(_, q)| q.clone()).unwrap_or_default(),
        )
    }
}
async fn probe_cli(name: &str) -> Quota {
    let Ok(binary) = polyclave_os::resolve_cli_binary(Path::new(name)) else {
        return Quota::default();
    };
    let mut cmd = tokio::process::Command::new(binary);
    cmd.args(["usage", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let work = async {
        let mut child = cmd.spawn().ok()?;
        let mut buf = Vec::new();
        child
            .stdout
            .take()?
            .take((1024 * 1024 + 1) as u64)
            .read_to_end(&mut buf)
            .await
            .ok()?;
        if buf.len() > 1024 * 1024 || !child.wait().await.ok()?.success() {
            return None;
        }
        Some(buf)
    };
    let Ok(Some(output)) = tokio::time::timeout(Duration::from_secs(5), work).await else {
        return Quota::default();
    };
    serde_json::from_slice::<Value>(&output)
        .map(|v| parse_quotas(&v))
        .unwrap_or_default()
}
async fn probe_deepseek(store: Store, client: Option<&reqwest::Client>) -> Quota {
    probe_deepseek_with_url(store, client, "https://api.deepseek.com/user/balance").await
}
const MAX_BALANCE_BODY: usize = 64 * 1024;
fn parse_balance_body(body: &[u8]) -> Option<f64> {
    if body.len() > MAX_BALANCE_BODY {
        return None;
    }
    parse_balance(&serde_json::from_slice(body).ok()?)
}
async fn probe_deepseek_with_url(
    store: Store,
    client: Option<&reqwest::Client>,
    url: &str,
) -> Quota {
    let work = async move {
        let client = client?;
        let secret = tokio::task::spawn_blocking(move || {
            let provider =
                crate::api_provider::ApiHubProvider::from_registered(&store, "deepseek-api")
                    .ok()?;
            if !provider.is_official_deepseek() {
                return None;
            }
            let binding = provider.credential_binding();
            polyclave_os::read_provider_credential_cached(&binding.service, &binding.account)
                .ok()
                .map(zeroize::Zeroizing::new)
        })
        .await
        .ok()??;
        let mut response = client
            .get(url)
            .bearer_auth(secret.as_str())
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        if response
            .content_length()
            .is_some_and(|n| n > MAX_BALANCE_BODY as u64)
        {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if chunk.len() > MAX_BALANCE_BODY - body.len() {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        parse_balance_body(&body)
    };
    Quota {
        balance: tokio::time::timeout(Duration::from_secs(5), work)
            .await
            .ok()
            .flatten(),
        ..Quota::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn parses_ratio_and_window_aliases() {
        let q = parse_quotas(
            &json!({"windows":[{"window":"5h","used":2,"limit":4},{"period":"7d","remaining_fraction":0.25}]}),
        );
        assert_eq!(q.five_hour, Some(50.0));
        assert_eq!(q.weekly, Some(75.0));
        let q = parse_quotas(
            &json!({"fiveHour":{"remaining":1,"limit":4},"seven_day":{"utilization":42}}),
        );
        assert_eq!(q.five_hour, Some(75.0));
        assert_eq!(q.weekly, Some(42.0));
        assert_eq!(
            parse_quotas(&json!({"five_hour_utilization":42})).five_hour,
            Some(42.0)
        );
        let q = parse_quotas(&json!({"5h":{"used":5,"limit":0},"7d":{"used_fraction":"NaN"}}));
        assert!(q.five_hour.is_none() && q.weekly.is_none());
    }
    #[test]
    fn rejects_bad_balances_and_oversized_body() {
        assert_eq!(
            parse_balance(&json!({"balance_infos":[{"currency":"CNY","total_balance":"-1"}]})),
            None
        );
        assert_eq!(
            parse_balance(&json!({"balance_infos":[{"total_balance":"NaN"}]})),
            None
        );
        assert_eq!(parse_balance_body(&vec![b' '; MAX_BALANCE_BODY + 1]), None);
        assert_eq!(
            parse_balance_body(br#"{"balance_infos":[{"currency":"USD","total_balance":"2"}]}"#),
            Some(2.0)
        );
    }
    #[tokio::test]
    async fn cache_coalesces_and_expires() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let collector = UsageCollector::default();
        let calls = AtomicUsize::new(0);
        let probe = || async {
            calls.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            vec![(
                "Codex",
                Quota {
                    five_hour: Some(12.0),
                    ..Default::default()
                },
            )]
        };
        let (a, b) = tokio::join!(
            collector.merge_with(vec![], Duration::from_secs(6), probe),
            collector.merge_with(vec![], Duration::from_secs(6), probe)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(a[0]["turns"], 0);
        assert_eq!(b[0]["five_hour"], 12.0);
        collector.cache.lock().await.as_mut().unwrap().0 = Instant::now() - Duration::from_secs(60);
        collector
            .merge_with(vec![], Duration::from_secs(6), probe)
            .await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
    #[tokio::test]
    async fn timeout_is_fail_soft() {
        let collector = UsageCollector::default();
        let rows = collector
            .merge_with(
                vec![json!({"vendor":"Codex","turns":1})],
                Duration::ZERO,
                || async { std::future::pending::<Vec<(&'static str, Quota)>>().await },
            )
            .await;
        assert_eq!(rows[0]["turns"], 1);
        assert_eq!(rows.len(), 1);
    }
    #[test]
    fn merges_live_usage_and_preserves_ledger() {
        let rows = merge(
            vec![json!({"vendor":"Codex","turns":3,"tokens":4,"cost":null,"context":null})],
            vec![
                (
                    "Codex",
                    Quota {
                        five_hour: Some(80.0),
                        ..Default::default()
                    },
                ),
                (
                    "DeepSeek",
                    Quota {
                        balance: Some(12.0),
                        ..Default::default()
                    },
                ),
            ],
        );
        assert_eq!(rows[0]["turns"], 3);
        assert_eq!(rows[0]["five_hour"], 80.0);
        assert_eq!(rows[1]["turns"], 0);
        assert_eq!(rows[1]["balance"], 12.0);
    }
    #[test]
    fn parses_balances_and_quotas() {
        assert_eq!(
            parse_balance(
                &json!({"balance_infos":[{"currency":"USD","total_balance":"4"},{"currency":"CNY","total_balance":"9.25"}]})
            ),
            Some(9.25)
        );
        let q = parse_quotas(
            &json!({"five_hour":{"remaining_percent":20},"weekly":{"used_percent":40}}),
        );
        assert_eq!(q.five_hour, Some(80.0));
        assert_eq!(q.weekly, Some(40.0));
    }
    #[test]
    fn ttl_expires_at_sixty_seconds() {
        let at = Instant::now();
        assert!(!expired(at, at + Duration::from_secs(59)));
        assert!(expired(at, at + Duration::from_secs(60)));
    }
    #[test]
    fn invalid_values_are_not_exposed() {
        let q = parse_quotas(
            &json!({"five_hour":{"remaining_percent":-1},"weekly":{"used_percent":101}}),
        );
        assert!(q.five_hour.is_none());
        assert!(q.weekly.is_none());
        assert_eq!(
            parse_balance(&json!({"balance_infos":[{"currency":"USD","total_balance":"2.5"}]})),
            Some(2.5)
        );
        assert_eq!(parse_balance(&json!({"balance_infos":[]})), None);
    }
}
