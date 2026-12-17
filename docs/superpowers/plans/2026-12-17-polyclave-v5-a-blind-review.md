# A-class follow-up group 4 · `a-blind-review`: read-only reviewers on every vendor, and one-shot output redaction

**Why (user, 2026-12-17).** The A-class follow-up review (`docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md`, group 4) found two gaps that were merged but not closed:

- **S3-C27.** MCP tools are narrowed for review_only Runs (`crates/polyclave-adapters/src/mcp.rs`, `definitions(..., turn.review_only)`), but the vendor's own native tools are not. In `crates/polyclave-core/src/runner.rs` (the `match work.run.vendor` launch, around lines 990–1026) only `Vendor::Mcode` has a reviewer launch (`mcode_acp_reviewer`). A review_only Run on `codex`, `claude`, `agy` or `dsh` starts exactly like a Worker, so its native tools can still write the worktree, run mutating shell commands and change vendor history. The review saw no actual overreach. A reviewer must be read-only by role, not only through MCP.
- **R31.** Regular CLI output goes through the launch-secret protection in `crates/polyclave-adapters/src/output.rs` (`launch_secrets`, `Redactor`), but the one-shot path (`bins/polyclaved/src/hub_api/one_shot.rs`, `read_output`, around lines 181–235, used for PR Gate reviewers and council seats; see also `crates/polyclave-hub/src/pr_gate.rs` around 3830–3856) pushes text and reasoning to the event stream and the reply without it. The review used synthetic markers only and saw no leak.

**Starting point.** main `952a9e7`. Read both review rows (S3-C27, R31) and the group 4 paragraph before starting.

## Dispatch

New Ticket, budget 5 Runs: two Workers (one per Task), one review, up to two fixes. Worker `agy` / `gemini-4-neon-medium` (`reasoning_effort: medium`). Review `mcode` / `MiniMax-M4` / `reasoning_effort: max` / `review_only` (user, 2026-12-17). Branch `lead/a-blind-review` from main `952a9e7`. Worker sandboxes cannot run cargo: the host gate runs fmt, clippy and workspace tests; CI runs on both OS. Gemini commits end with exactly `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`. No real vendor calls in tests; never read or log real credentials.

### Task 1 · review_only Runs launch read-only on every vendor (S3-C27)

Commit: `fix(core): launch review_only Runs read-only on every vendor`

Allowed paths: `crates/polyclave-core/src/**`, `crates/polyclave-core/tests/**`, `crates/polyclave-adapters/src/**`, `crates/polyclave-adapters/tests/**`, `crates/polyclave-os/src/**` (only for a reviewer Seatbelt or isolation profile), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. For a review_only Run, launch each vendor in a reviewer role whose native tools cannot write: the worktree, the repository's git state, and anything outside the Run's private scratch and the vendor's own session state. Use each vendor's own read-only mechanism where it has one (for example agy's ACP `PermissionPolicy::Reviewer`, codex's read-only sandbox, claude's tool restrictions or plan-style mode, dsh's read-only mode), and keep the existing external isolation (Seatbelt) as the boundary that holds even if the vendor's own setting is ignored: the reviewer profile denies writes to the worktree and `.git`. Mirror the existing `mcode_acp_reviewer` split. If a vendor has no way to run read-only and isolation cannot enforce it, refuse the review_only launch with a clear error (fail closed) rather than starting a writable reviewer; write which vendors are affected in the report.
2. Normal Workers, Hub and Manager turns keep their current permissions. Do not weaken any Worker test.
3. **Acceptance through the real path.** For each vendor, a review_only Run launched through the runner with a fake CLI started the way real vendors start (a `/bin/sh` wrapper that `exec`s a differently named binary) tries to write a synthetic marker into the worktree and into `.git`; the write is refused or the launch is refused, and the worktree and `.git` are unchanged afterwards. The same fake, launched as a normal Worker, can still write the worktree. The tests fail on main `952a9e7` for at least `agy`, `codex`, `claude` and `dsh`. Where a check needs nested `sandbox-exec` or another host-only feature, mark the test as host-only in the report; the host gate runs it.

### Task 2 · one-shot output gets the same launch-secret redaction (R31)

Commit: `fix(hub): redact launch secrets in one-shot reviewer and council output`

Allowed paths: `bins/polyclaved/src/hub_api/**`, `bins/polyclaved/tests/**`, `crates/polyclave-adapters/src/output.rs`, `crates/polyclave-adapters/src/lib.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Route one-shot output (text, reasoning and any error tail) through the same protection regular CLI output uses: the launch's own secret values (`launch_secrets`) and the `Redactor` that holds a possible secret prefix until a confirmed normal end, and discards it on cancel. The event stream, the returned reply, the PR Gate review text and any stored or logged copy must never contain a launch secret. Reuse `output.rs`; do not write a second redactor.
2. **Acceptance through the real path.** A PR Gate one-shot reviewer (and a council seat) driven through the daemon's one-shot entry with a fake CLI (the `/bin/sh` wrapper shape) that prints the launch's synthetic token, whole and split across lines and across stdout chunks, plus a normal review: the streamed events, the reply and the stored review contain `[redacted]` and never the synthetic token; a cancelled one-shot drops the held prefix. The test fails on main `952a9e7`.

**Review.** One `review_only` Run by `mcode` / `MiniMax-M4` / `max` after both Tasks, scoped to `952a9e7..<head>`. It must check that each acceptance test exists, goes through the production path and would fail without the fix, and that no existing assertion was weakened.

**Checks.** Host gate: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `scripts/privacy-scan.sh`; CI green on macOS and Windows. Report what was verified only with fakes and what still needs a real vendor check (the merge reviewer runs one real review_only Run per affected vendor after the merge, with the user's OK).
