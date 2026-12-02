use polyclave_store::Store;
use serde_json::{json, Value};
use std::{
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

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
    fn visit(v: &Value, window: Option<&str>, q: &mut Quota) {
        match v {
            Value::Object(m) => {
                let name = ["name", "label", "window", "period", "type"]
                    .iter()
                    .filter_map(|k| m.get(*k).and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase();
                let own =
                    if name.contains("5h") || name.contains("5 hour") || name.contains("five_hour")
                    {
                        Some("five")
                    } else if name.contains("week") || name.contains("7d") {
                        Some("week")
                    } else {
                        window
                    };
                for (key, val) in m {
                    let k = key.to_lowercase();
                    let w = if k.contains("five_hour") || k.contains("5_hour") || k == "fivehour" {
                        Some("five")
                    } else if k.contains("week") || k.contains("seven_day") {
                        Some("week")
                    } else {
                        own
                    };
                    let n = number(val).and_then(|n| {
                        if k.contains("percent") || k.contains("percentage") {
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
                            if w == "five" {
                                q.five_hour = Some(used);
                            } else {
                                q.weekly = Some(used);
                            }
                        }
                    }
                    visit(val, w, q);
                }
            }
            Value::Array(a) => {
                for x in a {
                    visit(x, window, q);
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

#[derive(Clone, Default)]
pub struct UsageCollector {
    cache: Arc<Mutex<Option<CachedUsage>>>,
}
type CachedUsage = (Instant, Vec<(&'static str, Quota)>);
fn expired(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) >= Duration::from_secs(60)
}
impl UsageCollector {
    pub async fn merge(&self, store: Store, rows: Vec<Value>) -> Vec<Value> {
        let mut cache = self.cache.lock().await;
        if cache
            .as_ref()
            .is_none_or(|(at, _)| expired(*at, Instant::now()))
        {
            let (agy, deepseek) = tokio::join!(probe_agy(), probe_deepseek(store));
            *cache = Some((
                Instant::now(),
                vec![("Antigravity", agy), ("DeepSeek", deepseek)],
            ));
        }
        merge(
            rows,
            cache.as_ref().map(|(_, q)| q.clone()).unwrap_or_default(),
        )
    }
}
async fn probe_agy() -> Quota {
    let Ok(binary) = polyclave_os::resolve_cli_binary(Path::new("agy")) else {
        return Quota::default();
    };
    let mut cmd = tokio::process::Command::new(binary);
    cmd.args(["usage", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let Ok(Ok(output)) = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await else {
        return Quota::default();
    };
    if !output.status.success() || output.stdout.len() > 1024 * 1024 {
        return Quota::default();
    }
    serde_json::from_slice::<Value>(&output.stdout)
        .map(|v| parse_quotas(&v))
        .unwrap_or_default()
}
async fn probe_deepseek(store: Store) -> Quota {
    let work = async move {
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
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .ok()?;
        let response = client
            .get("https://api.deepseek.com/user/balance")
            .bearer_auth(secret.as_str())
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let v: Value = response.json().await.ok()?;
        parse_balance(&v)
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
