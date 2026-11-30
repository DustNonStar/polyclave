Verdict: PASS

Review of Task 5 (`c533192 refactor: remove the host cua lock`, the only commit after `97bf953`). The commit message matches the plan exactly. Static review only.

## Blocking

None.

## Should-fix

None.

## Nit

1. `apps/polyclave-app/ui/src/views/statusbar.ts:58`: the removal left a stray blank line between the `if (S.pause.paused) { ... }` block and `byId('counts')`. Delete the extra blank line.
2. `crates/polyclave-store/src/stage4.rs:14` and `crates/polyclave-store/src/writer.rs:133` both run `DROP TABLE IF EXISTS cua_lock_state`. The `writer.rs` one runs on every open, outside the `user_version` gate, and is the one that matters for existing ledgers. The `stage4::SCHEMA` copy only runs for fresh or new-version ledgers, so it is harmless but redundant. Keep one, ideally the `writer.rs` one with a comment saying why.
3. `crates/polyclave-os` `desktop_idle_secs` (`unix.rs:373`, `windows.rs:712`, `lib.rs:22`) lost its only production caller (the removed `cua_acquire` handler). It is still `pub`, so there is no dead-code warning. Consider removing it in a later cleanup. The plan does not require this.
4. The test fn names `stage4_cua_mutex_hybrid_...` (`crates/polyclave-store/tests/store.rs:730`) and `stage4_cua_reclaim_...` (`bins/polyclaved/src/hub_api/tests.rs:2512`) keep "cua". The plan allows this.

## Checks against Task 5

"Do" items:
- Routes and handlers: the four routes, `CuaAcquireBody`, `CuaReleaseBody` and the handlers are removed (`bins/polyclaved/src/hub_api/http.rs:139-142` and `1113-1160` in the old file).
- DTO and topic: `CuaLockDto` is removed from `dto.rs`, from the `lib.rs` export list and from `proto.ts`. `ChangeTopic::Cua` is removed from `events.rs:22`. `proto.ts` shows only the two expected line changes, consistent with regeneration. I could not confirm it is byte-identical to generator output.
- Store: `cua_state`, `cua_acquire`, `cua_release`, `cua_reclaim` and `read_cua` are removed. `stage4.rs` is kept with Evolution and `local_embedding`. The table is no longer created and is dropped on open (`writer.rs:133`). There is no `user_version` bump.
- UI: the settings card, status-bar indicator, `api.cua` and `api.reclaimCua`, `S.cua`, and the `sync()` destructuring and assignment in `app.ts:93-103` are removed consistently. The array destructure and the `Promise.all` list were edited in step. The i18n keys (`status.cuaLocked`, `settings.cua*`, `settings.locked`, `settings.idle`, `settings.reclaimDesktop`, `settings.desktopReclaimed`, `settings.agent`) are removed from both `en` and `zhCN`. The `zhCN` type is keyed on `typeof en`, so a mismatch would be a `tsc` error. A repo-wide grep finds no remaining non-doc references. The only `cua` mentions left are the narrative lines in `REVIEWER.md`, the test names, and the new tests.
- No new dependency (no `Cargo.toml`, `Cargo.lock` or `package*.json` change), no `user_version` change, and `proto.ts` touched only by this regeneration. No secrets, tokens or private paths were added. The new tests use the literal `cap-token` test fixture, as the existing tests do.

New tests:
- `removed_cua_routes_return_not_found` (`hub_api/tests.rs:5128`) checks GET `/api/cua` and POST acquire, release and reclaim with valid auth and Host. On revert the routes return 200 or 409, so it would fail.
- `opening_drops_cua_table_and_preserves_stage4_tables` (`tests/store.rs:1512`) recreates the table with a row, inserts a `local_skills` row (the columns match the schema), reopens, and asserts the table is gone, the other three stage-4 tables remain, and the skill row survives. It fails if the `DROP` is reverted.
- `cua_is_not_a_change_topic` (`events.rs`, new `mod tests`) asserts that `"cua"` no longer deserializes. It fails on revert. The plan says "no longer serializes a `cua` value". Since the variant is gone, this is the right testable form.

Existing tests:
- The three authorized edits are the only edits to existing tests. Only the CUA blocks were deleted. The memory, evolution, skills and community assertions, and the pairing, notification and evolution browser steps, are intact (the browser test comment was updated too).
- `PLAN-ISSUES.md` records each removal as a `[detail]` item with file:line and what it asserted. The recorded line numbers are the pre-change ones.
- `Error::BusyError` and `ConflictError` are still used elsewhere (`hub.rs`, `runner.rs`, `mcp.rs`), so removing the CUA callers leaves no orphaned variant.

## Could not verify

- No cargo or npm gates ran: fmt, clippy `-D warnings`, `cargo test`, the `generated_types_match_source_control` test, `tsc`, `npm run build`, `test:browser`, `privacy-scan`. Unused imports are the most likely clippy or tsc risk. I read the diff and saw none: `Error`, `params` and `ChangeTopic` are still used in `stage4.rs` by the Evolution code, and `post_json` is still used in `tests.rs`.
- Whether the router has an SPA or catch-all fallback that would turn an unknown `/api/cua*` path into something other than 404. I only see the router's explicit routes, and the new test would reveal it on the host.
- Whether `proto.ts` is byte-identical to the generator's output.
