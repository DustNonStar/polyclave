# A-class follow-up · `agy-token-refresh`: discard a refreshed managed login and relink it

**Why (user, 2026-12-17).** During Worker Run re99c9557 agy refreshed its unified token (`antigravity-cli/antigravity-oauth-token-unified`) by writing a new file and renaming it over Polyclave's symlink in the Run home. The next Run r2cf988b9 saw a regular file, `version()` failed, and the Run was correctly refused with LoginNeedsRelink. The previous writeback/receipt design was rejected: the bridge would receipt any file at that path, so a prompt-injected Worker could replace the user's real `~/.gemini` login. The user chose: never write back; discard and relink (the manual fix that worked).

**Starting point.** main `95dca56`. Keep the current link mode (symlink on Unix, copy on Windows) for every agy entry. No copy mode on Unix, no receipts, no nonce, no env var, no bridge change. Only refreshing entries (`antigravity-unified-session`, `antigravity-cli/antigravity-oauth-token-unified`) may discard a changed destination and relink from the source.

## Dispatch

New Ticket extension, budget 2 further Runs (one Worker, one review). Worker `dsh` / `deepseek-official/deepseek-flash` / `reasoning_effort: max`. Review `agy` / `gemini-4-hydrogen-medium` / `review_only`. Branch `lead/agy-token-refresh` from main `95dca56`. Worker sandboxes cannot run cargo: the host gate runs fmt and checks; CI runs on both OS. Every commit carries the DeepSeek name-only line (no Co-authored-by trailer). No real agy runs; never read or log the replaced file's contents.

### Task 1 · discard a refreshed agy login and relink it

Commit: `fix(adapters): discard a refreshed agy login and relink it`

Allowed paths: `crates/polyclave-adapters/src/managed_login.rs`, `crates/polyclave-adapters/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Keep the current link mode (symlink on Unix, copy on Windows) for every agy entry. No copy mode on Unix, no receipts, no nonce, no env var, no bridge change.
2. Only for the refreshing entries (`antigravity-unified-session`, `antigravity-cli/antigravity-oauth-token-unified`): in `sync_entry`, when a ledger record exists and the destination is no longer the recorded link/copy, discard it if and only if the destination parent still has the recorded identity and the destination is a regular file (not a symlink, not a directory), owned by the current user, with one link. Discard = move it into the host-only registry without opening or reading it, check the moved object again (same identity, still a regular single-link file owned by the user), then delete it; if the check fails, restore and return LoginNeedsRelink. Then link/copy afresh from the source and record it, as for a new entry.
3. Everything else stays refused with LoginNeedsRelink: a symlink pointing anywhere else, a file owned by another user, a hard-linked file (nlink 2), a directory, a swapped parent, and any non-refreshing entry (for example `antigravity-cli/antigravity-oauth-token`) that became a regular file.
4. Never write to, rename or touch the user's source login. Never read or log the replaced file's contents; only metadata/digest-free identity checks.

**Tests (dummy fixture content only; each must fail on main where it applies):**
- Real path: the fake agy (a `/bin/sh` wrapper that `exec`s a differently named binary) replaces the unified token by rename during a Run; the next Run starts without LoginNeedsRelink, the destination is again the managed link to the source, and the source bytes and identity are unchanged.
- A replacement made from outside a Run is also discarded, never used and never copied to the source.
- Refused: symlink swapped to another target; hard-linked regular file (nlink 2); swapped destination parent; non-refreshing entry turned into a regular file. Not-owned file: test it only where chown works, otherwise cover it in a unit test of the ownership check.
