Verdict: PASS

# Round 2 re-review: keychain credential cache (9ab57b8, edcec58)

Scope: `git diff 9ab57b8~1 HEAD` (3 files). No source files modified. I did not run the test suite; this is a read-only review.

## Limitation

Branch `polyclave/rcdf89877` does not exist in this worktree, so I could not re-read my round-1 report. I checked the code against the reviewer decision as stated in the task (opt-in only for the Claude token and the Hub API key, GitHub/PR Gate/desktop reads fresh, 60 s TTL with the window documented, per-key slot lock, timestamp after load, negative caching and zeroizing out of scope). I did not tick off individual round-1 finding IDs. If the round-1 file has findings beyond those themes, they need a separate check.

## Decision points: resolved, with evidence

- **Opt-in, not default.** `read_provider_credential` (`crates/polyclave-os/src/lib.rs:323`) is uncached again. The cached variant is a separate function at `lib.rs:343`.
- **Cached callers are exactly two.** `crates/polyclave-adapters/src/lib.rs:374` (Claude token) and `crates/polyclave-hub/src/api_provider.rs:28` (Hub API provider key).
- **Fresh reads elsewhere.** `crates/polyclave-hub/src/pr_gate.rs:229` (GitHub) and `apps/polyclave-app/src-tauri/src/keyring.rs:72` (desktop) still use `read_provider_credential`.
- **TTL 60 s and the window documented.** `lib.rs:281`, with the doc comment on `lib.rs:340-342` stating a deletion made in the desktop process can be used by the daemon for up to 60 s.
- **Timestamp after load.** `cached_read` (`lib.rs:304-318`) calls `clock()` after `load()`. The test `cache_timestamp_is_taken_after_loading` covers it.
- **Per-key slot lock.** `credential_slot` (`lib.rs:287`) returns an `Arc<Mutex<..>>` per `(service, account)`. A test checks that slots are shared per key and that different keys don't block each other.
- **Negative caching and empty values.** Errors and empty strings are never stored. `cached_read` clears the slot before loading (`lib.rs:315`), and `update_cached_credential` maps `""` to `None` (`lib.rs:298`). A test covers both.

## New-defect checks

- **Lock ordering: no nesting.** `credential_slot` takes the map lock, clones the `Arc`, and drops the guard before it returns (`lib.rs:287-294`). Callers lock the slot afterwards (`lib.rs:349`, `lib.rs:362`). The map lock is never held while a slot lock is taken or while Keychain I/O runs, so no ordering cycle is possible.
- **Poisoning.** Both the map lock and the slot locks use `unwrap_or_else(|e| e.into_inner())`. A panic in a `load` closure can't wedge the cache. The slot was already cleared before `load`, so a poisoned slot can't expose a stale value.
- **`write_provider_credential` holds the slot lock across `set_password` (`lib.rs:362-367`).** This is acceptable. It blocks only cached reads of the same key in the same process, and it makes the write and the cache update atomic with respect to those reads. A Keychain prompt on write would stall the Claude token or API key read for that key until it resolves. The only writer is the desktop process, which does no cached reads, so there is no practical impact.
- **Write-through only helps the writing process.** The daemon's cache is not updated by desktop writes or deletes; the 60 s window is the real bound. This matches the documented behaviour. The write-through code is harmless but gives no benefit across processes. It is optional to remove.
- **Failed write.** The `?` at `lib.rs:365` returns before the cache update, so a failed `set_password` leaves the cache untouched. This is correct.
- **Delete path.** The desktop deletes by writing `""` (`keyring.rs:123`). That clears the slot (`lib.rs:298`), consistent with the no-empty-caching rule.
- **Test isolation.** The new tests (`lib.rs:371` onward) use local `Option` slots, an injected clock and a local `Mutex<CredentialCache>`. They never touch the global `CREDENTIAL_CACHE` or the real Keychain.
- **Existing tests.** The diff only adds tests. None were modified or removed.

## Findings (non-blocking)

1. **Nit, no test for the public wrapper.** `read_provider_credential_cached` (`lib.rs:343`) has no test, because it calls the real Keychain. The injectable `cached_read` covers the logic. The remaining untested part is wiring the global cache to the TTL and the loader, which is small and visible in review.
2. **Nit, `claude_auth_environment` still reads the real Keychain in tests.** `adapters/src/lib.rs:374` does this unless `set_claude_keychain_disabled(true)` has been called. This is unchanged from before and not a regression. With the cache on, a test that reads a real token could see that value for up to 60 s inside one process. Tests that care should keep using the disable switch.
3. **Nit, the TTL starts after the load.** A slow Keychain read lengthens the staleness window by the load time. This follows from the reviewer's choice of timestamp after load. It is bounded and not worth changing.

No blocking issues found.
