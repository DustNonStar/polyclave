Verdict: CHANGES REQUESTED

Review of 9ab57b8 "fix(os): cache native credential reads for ten minutes" (crates/polyclave-os/src/lib.rs only).

## Blocking

1. **A key deleted or rotated in the desktop app stays usable by the daemon for up to 10 minutes.**
   The desktop app is a separate process. `delete_key` (apps/polyclave-app/src-tauri/src/keyring.rs:123) calls `write_provider_credential(.., "")`. That only invalidates the cache inside the app process (lib.rs:351-366). The daemon's `CREDENTIAL_CACHE` (lib.rs:284) is untouched. Daemon callers keep the old secret until the TTL ends:
   - Claude token: crates/polyclave-adapters/src/lib.rs:374
   - GitHub bot and reviewer tokens: bins/polyclaved/src/hub_api/http.rs:1282, bins/polyclaved/src/hub_api.rs:783-784 (observer start), crates/polyclave-hub/src/pr_gate.rs:229
   - Provider keys: crates/polyclave-hub/src/api_provider.rs:28

   A user who deletes or rotates a compromised or revoked token can still see it used for PR Gate publishes and Claude Runs. This is the main security-relevant regression. The 10-minute bound satisfies "changes picked up within the TTL", but not deletion semantics.
   Fix, either of these:
   - Add a daemon endpoint (or reuse an existing one) that the app calls after `save_key`/`delete_key`, running a new pub `invalidate_provider_credential(service, account)` that removes the cache key.
   - Or leave the PR Gate publish token uncached and cache only the hot prompting paths (Claude Run, Hub turn).

   Also document the residual window in the doc comment (lib.rs:317-319), which currently says only "picking up external changes".

## Should-fix

2. **The global Mutex is held across the keyring call** (lib.rs:322-345; write path lib.rs:352-366).
   - Not a deadlock: there is a single lock, no nesting, and `load` does not re-enter the cache. Poisoning is handled by `unwrap_or_else(|e| e.into_inner())` (lib.rs:325, 355).
   - It is a latency risk. A macOS Keychain prompt blocks until the user answers, and every other credential read in the daemon queues behind it, including unrelated accounts, PR Gate publish and observer start. These run on `spawn_blocking`/`run_blocking`, so they also tie up blocking-pool threads.
   - Serialising concurrent misses on the same key avoids duplicate prompts, which is good. A per-key slot (for example `Arc<Mutex<Option<..>>>` per key, with the map lock held only briefly) keeps that without blocking other keys.
   - Minimum: keep the single lock but document the choice. Better: per-key lock.

3. **`save_key` now confirms from the cache, not the keychain.** `save_key` calls `write` then `masked()` (keyring.rs:107-108). `masked()` reads the entry `write` just inserted, so the "saved" status no longer proves a keychain read-back. Fix: add an uncached read (for example `read_provider_credential_fresh`) for the post-save check.

4. **Missing or denied credentials are not cached, by design.** A user who denies the prompt, or has not configured a key, still hits the keychain on every call, so prompt storms are only partly fixed. Consider a short negative cache (for example 30 s), kept separate from the error handling at keyring.rs:55-66.

## Nit

5. `Instant::now()` is evaluated at lib.rs:329, before `load()`. If the user sits on a Keychain prompt, the TTL starts at prompt time, so the entry expires early. This is conservative, not a bug. Taking the time after the load is more accurate.
6. `write_provider_credential(.., "")` stores an empty password via `set_password("")` instead of deleting the entry (keyring.rs:123, lib.rs:356). This is pre-existing, but the empty-removes-key branch (lib.rs:290-292) relies on it. `delete_credential` would be cleaner.
7. The cached `String` is not zeroized on eviction, although callers wrap results in `Zeroizing` (api_provider.rs:29). Consider `Zeroizing<String>` in `CredentialCache`.
8. The `(String, String)` key allocates on every read (lib.rs:321). Negligible.

## Checked and fine (with evidence)

- **TTL boundary:** `saturating_duration_since(inserted) < ttl` (lib.rs:305-306). Age equal to TTL is expired, and the test at lib.rs:402-406 covers it.
- **Errors and empty values are never cached:** `load()?` returns before the insert (lib.rs:311), and `update_cached_credential` skips empties (lib.rs:290). The test at lib.rs:412-437 covers both. The stale entry is removed before the load (lib.rs:310), so a failed reload does not serve the old value.
- **Write invalidation within one process:** success inserts or removes the entry (lib.rs:359-365). On failure the `?` returns before the cache is touched, which is correct because the store is unchanged.
- **Callers:** grep found 7 non-test call sites of `read_provider_credential` (the six daemon/adapter/hub sites in finding 1, one of which, hub_api.rs:783-784, is two calls) plus the desktop `masked()` at keyring.rs:72. Only the desktop app writes. Only deletion or rotation (finding 1) needs fresher data than the TTL gives.
- **Tests do not touch the real Keychain:** the new tests use only `cached_read` and `update_cached_credential` with closures (lib.rs:369-460). They use no `keyring::Entry` and no global static.
- **No existing test changed:** in `git show 9ab57b8` the only removed lines are the old `read_provider_credential` body. The only addition is the `credential_cache_tests` module.
- **No new dependency:** the cache uses std `HashMap`, `Mutex`, `OnceLock`, `Instant`. The `keyring` entries in crates/polyclave-os/Cargo.toml:16,28 are unchanged.
- **Windows:** the same cache and the `keyring` windows-native path apply. The read closure and `write_provider_credential` are gated on `any(macos, windows)`. Other platforms still return `Unsupported` and cache nothing (lib.rs:337-343).

## Could not verify

- `cargo test -p polyclave-os` and clippy did not run. The sandbox denied writes under `target/` ("Operation not permitted"), so results come from reading the diff.
- Windows behaviour was not run: Credential Manager access, `set_password("")` semantics, and `-D warnings` for unused imports on non-macOS/Windows targets.
- Real Keychain prompt behaviour and blocking duration under the held lock (finding 2).
- Whether the daemon and desktop app ever share a process. I took the brief's statement that they are separate.
- `main` does not exist as a ref in this worktree (`main..HEAD` failed), so I reviewed `git show 9ab57b8` directly.
- The line numbers for lib.rs come from a grep of the working tree. I did not re-read every cited line after writing.
