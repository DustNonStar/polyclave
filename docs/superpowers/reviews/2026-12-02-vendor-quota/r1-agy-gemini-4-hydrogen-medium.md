# Blind Code Review: `dot/vendor-quota`

- **Reviewed range:** `f8569af..HEAD` (commits `ec94241`, `9d53945`)
- **Files reviewed:**
  - `crates/polyclave-hub/src/usage.rs`
  - `crates/polyclave-hub/src/lib.rs`
  - `crates/polyclave-hub/Cargo.toml`
  - `bins/polyclaved/src/hub_api.rs`
  - `bins/polyclaved/src/hub_api/http.rs`
- **Verdict:** **APPROVE WITH NITS**

---

## Verification Summary

All requested static and unit checks were run against `HEAD` (`9d53945`) and passed:

- `cargo fmt --all -- --check` — passed (exit 0)
- `cargo clippy --locked -p polyclave-hub --lib -- -D warnings` — passed (exit 0)
- `cargo clippy --locked -p polyclaved -- -D warnings` — passed (exit 0)
- `cargo test --locked -p polyclave-hub --lib usage::tests` — **8 passed, 0 failed, 0 ignored** (`141 filtered out`)

> **Note on verification scope:** All 8 unit tests in `crates/polyclave-hub/src/usage.rs` exercise pure parsing, merge, TTL, coalescing, and timeout logic with in-memory fixtures. Live `probe_cli` subprocess execution (`agy`, `codex`, `claude`) and live HTTPS requests to `api.deepseek.com/user/balance` were not executed in this sandboxed review environment.

---

## Checklist Findings

### 1. Security & Privacy — Pass
- **Zero credential/secret/stderr leakage:**
  - `probe_deepseek_with_url` in `crates/polyclave-hub/src/usage.rs` reads the provider secret inside `tokio::task::spawn_blocking` via `polyclave_os::read_provider_credential_cached` and wraps it in `zeroize::Zeroizing::new`. The secret is passed solely to `.bearer_auth(secret.as_str())` and is never logged, serialized, or included in error values.
  - `probe_cli` sets `.stdin(Stdio::null())` and `.stderr(Stdio::null())`, so raw CLI stderr is never captured, logged, or returned.
- **Official endpoint & redirect guard:**
  - `probe_deepseek_with_url` checks `if !provider.is_official_deepseek() { return None; }` before reading credentials from the keychain or building the HTTP client.
  - `reqwest::Client::builder()` explicitly sets `.redirect(reqwest::redirect::Policy::none())` and `.timeout(Duration::from_secs(5))`, preventing bearer token leakage via HTTP redirects.
- **Bounded reads:**
  - DeepSeek HTTP response reading enforces `MAX_BALANCE_BODY` (`64 * 1024` bytes) both upfront via `response.content_length()` and incrementally during `response.chunk().await` (`chunk.len() > MAX_BALANCE_BODY - body.len()`).
  - `probe_cli` enforces `output.stdout.len() > 1024 * 1024` (1 MiB) before JSON parsing (see Nit #1 below regarding post-hoc vs streaming bound).

### 2. Correctness & Edge Cases — Pass (with Nits)
- **`parse_quotas` (`crates/polyclave-hub/src/usage.rs`):**
  - Correctly normalizes `used_percent`, `remaining_percent`, `used_fraction`, `remaining_fraction`, `utilization`, and `used`/`limit` or `remaining`/`limit` ratios.
  - Rejects `limit <= 0.0`, `NaN`/`Inf` (via `number()`'s `is_finite()`), and out-of-range percentages outside `0.0..=100.0` (verified for both direct values and inverted `100.0 - remaining`).
- **`parse_balance` (`crates/polyclave-hub/src/usage.rs`):**
  - Prefers the `"CNY"` entry in `balance_infos`, falls back to the first entry when `"CNY"` is absent, and rejects negative or non-finite values.
- **`merge` (`crates/polyclave-hub/src/usage.rs`):**
  - Preserves existing 24h SQLite ledger rows (`tokens`, `cost`, `context`, `turns`) from `Store::hub_local_usage` when merging `five_hour`, `weekly`, and `balance`.
  - Inserts zero-turn vendor rows (`turns: 0, tokens: 0, cost: null, context: null`) when live quota/balance is present for a vendor not yet in the 24h ledger, and skips vendors with all-`None` quotas.
- **`UsageCollector` cache & fail-soft timeout (`crates/polyclave-hub/src/usage.rs` & `bins/polyclaved/src/hub_api/http.rs`):**
  - 60s TTL (`expired` checks `>= Duration::from_secs(60)`) with `tokio::sync::Mutex` held across the bounded `merge_with` probe (`Duration::from_secs(6)`), coalescing concurrent `/hub/usage` requests and failing soft to ledger-only rows on timeout.
  - Blocking SQLite (`store.hub_local_usage()`) and keychain (`ApiHubProvider::from_registered` / `read_provider_credential_cached`) calls are properly offloaded to `run_blocking` / `spawn_blocking`.

### 3. Cross-Platform Compatibility & Tests — Pass
- No platform-specific imports or unguarded `#[cfg(...)]` symbols exist in `crates/polyclave-hub/src/usage.rs` or `bins/polyclaved/src/hub_api/http.rs`.
- `polyclave_os::resolve_cli_binary` and `tokio::process::Command` with `.kill_on_drop(true)` are compatible with both macOS and Windows.
- `crates/polyclave-hub/Cargo.toml` adds only existing `tokio` features (`process`, `time`, `macros`) already in the workspace lockfile.

---

## Findings & Recommendations

### Minor / Nits

1. **Post-hoc CLI `stdout` size check in `probe_cli` (`crates/polyclave-hub/src/usage.rs`):**
   - `cmd.output().await` buffers the entire child `stdout` into memory before `output.stdout.len() > 1024 * 1024` is checked. A buggy or verbose CLI producing large output within the 5s timeout could allocate unbounded memory before being discarded.
   - **Recommendation:** Spawn the child (`cmd.spawn()`) and read from `child.stdout` with `tokio::io::AsyncReadExt::take((1024 * 1024 + 1) as u64)` so memory usage is strictly bounded during streaming, matching the streaming bound pattern already used in `probe_deepseek_with_url`.

2. **Single-client reuse in `probe_deepseek_with_url` (`crates/polyclave-hub/src/usage.rs`):**
   - A fresh `reqwest::Client` is built on every cache-miss probe (at most once per 60s). This is low-frequency and safe, though storing a pre-built `Client` on `UsageCollector` would avoid repeated TLS root/connector initialization.

3. **Key-name edge case in `parse_quotas` (`crates/polyclave-hub/src/usage.rs`):**
   - `k == "utilization"` matches nested keys like `{"seven_day": {"utilization": 42}}`, whereas a flat key like `"five_hour_utilization": 42` would not match `k == "utilization"` (nor `k.contains("percent")` / `k.contains("fraction")`). If any CLI emits `<window>_utilization`, changing `k == "utilization"` to `k.contains("utilization")` would cover it cleanly.

---

## Conclusion

The implementation is clean, well-bounded, and adheres to Polyclave's credential isolation and fail-soft patterns. Recommend **APPROVE WITH NITS** (none of the nits block merge; they can be addressed in a follow-up if desired).
