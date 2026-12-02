# Review: batch 6A Task D4 (commit 6d19572, diff 6b1a121..6d19572)

Static review only. I could not run `cargo test` or `sandbox-exec` here (the build directory and nested sandboxing are blocked in this environment), so the runtime behaviour of the new test is judged from reading it, not from a run.

## Verdict

Approve. Important: 0. Nits: 3. All five checks pass; the findings below are test-coverage gaps and an accepted-risk note.

## Checks

1. **Metadata allowance: pass.**
   - Only `file-read-metadata` is granted, as `(literal ...)` rules, at `crates/polyclave-adapters/src/claude.rs:319`. A literal is not a subpath, and there is no `file-read-data`, so contents and directory listings of the state root and the intermediate directories stay denied.
   - `state_ancestor_literals` (`claude.rs:330-352`) emits the state root plus every directory strictly between it and each allowed path. `take(len - 1)` excludes the path itself, which already has a read exception.
   - The allowed paths are the isolated home, every root and the canonicalised config literal (`claude.rs:231-232`, `241-244`), so the intended set is covered.
   - The rule comes after the state denial (`claude.rs:317-318`), so it takes effect. SBPL is last-match-wins.
   - Paths go through `escape_sbpl_path` (`claude.rs:343`), which rejects quotes, backslashes, NUL and newlines.
   - `state_dir` is canonicalised in `detect` (`claude.rs:27`), so `strip_prefix` is consistent as long as callers pass canonical roots, as the existing code already assumes.
2. **Vendor split: pass.**
   - The user keychain denial is skipped only when `vendor == Vendor::Agy` (`claude.rs:256`).
   - `/Library/Keychains` and `/System/Library/Keychains` are unconditional (`claude.rs:252-254`).
   - Loopback bind and inbound, and outbound `localhost:*`, are added only for agy (`claude.rs:283-289`). The dsh and Claude branches are unchanged, with dsh still using its specific ports.
3. **Rule ordering: pass.**
   - The order is: read allow, state deny, metadata allow, sensitive deny, agy network allows, write allow, outbound.
   - The metadata allow comes before the sensitive deny, so the sensitive deny still wins on any overlap.
   - Nothing added touches `file-write*`, so the write boundary is intact.
   - The agy lines end in `\n` and are interpolated on their own line, so the SBPL stays well-formed. An empty `agy_loopback` leaves no stray token.
4. **Test: pass with gaps.**
   - `tests/worker.rs` (new test, roughly lines 1979-2085) asserts the metadata literals for five ancestors on both agy and dsh profiles.
   - It also runs `stat` on the state root (expected to succeed) and `ls` of the state root and `cat` of `state/tmp/mcp-turn-99.json` (expected to fail) through `/usr/bin/sandbox-exec`.
   - It checks the agy loopback, bind and inbound text, the absence of the user keychain denial for agy, and its presence plus no bind for dsh.
5. **Windows build safety: pass.**
   - `MacosSeatbeltIsolation` and its impl are gated by `#[cfg(target_os = "macos")]` (`claude.rs:11`, `24`), and the new helper sits inside that impl.
   - `PathBuf` is imported under the same cfg (`claude.rs:12`). `Vendor` is imported unconditionally and is not macOS-specific.
   - The test is `#[cfg(target_os = "macos")]` and its `std::os::unix` use is inside it.
6. **Report hygiene:** this file uses repository-relative paths only.

## Findings

- **Nit (test coverage): no Claude vendor profile assertions.** Spec D4 step 4 asks for profile-text checks on all three vendors, but the test builds only agy and dsh profiles. The Claude profile (the `build_profile` path) is not checked for the metadata literals, the keychain denial or the absence of agy loopback rules. A regression there would pass. Add a `build_profile` assertion.
- **Nit (test strength): no positive control and no system-keychain assertion.**
  - The `ls` and `cat` failures prove the denial only if the harness itself works, and `stat` succeeding is the only control. A `cat` of a file inside an allowed root that succeeds would rule out the sandbox denying `cat` for unrelated reasons.
  - Nothing asserts that the system keychain denials remain in the agy profile, which check 2 requires.
  - The test also does not pin the ordering (metadata allow after the state deny), so a reorder would be caught only by the runtime `stat` check.
- **Nit (accepted risk, spec-mandated): agy loopback is port-wide.** `network-bind`/`network-inbound` on `localhost:*` and outbound `(remote tcp "localhost:*")` let an agy Worker reach any local TCP service, including the host MCP endpoint and other local daemons. This matches decision 19 and Task D4. The redundant per-port mcp rule is harmless. The 2026-12-02 note should state that agy is intentionally not loopback-confined.
