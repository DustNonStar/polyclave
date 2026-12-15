# M00 · `mmx` minimal text path (job `m00-mmx-text`)

**Goal.** Give the host one verified way to send a text request to MiniMax through the user's subscription login, as [D31](../specs/v5/31-minimax.md) step 2 requires: an explicit model, a parsed reply, a receipt that records the model the service actually returned, and clear errors for timeout, cancel, quota, sign-in and bad output. Nothing is wired into Hub roles, Workers or the UI in this job; that is M09.

**Facts on 2026-12-15 (user and merge reviewer).**
- `mmx` 1.0.31 is a Node script (`mmx-cli/dist/mmx.mjs` under the Homebrew prefix). Read it to learn the `--output json` shape; do not guess it.
- The user signed in with OAuth (`mmx auth login --recommend --region=cn`); credentials are in `~/.mmx/config.json`, endpoint `api.minimaxi.com`. TokenPlan, one shared "general" quota pool. The user has used `MiniMax-M4` on this subscription.
- `mmx` exit codes from its source: 1 general, 2 usage, 3 auth, 4 quota, 5 timeout, 6 network, 130 interrupted.
- Relevant flags: `text chat --model <id> --messages-file - --max-tokens <n> --output json --non-interactive --quiet --no-color --timeout <s> --region cn`. Never pass `--api-key`, never read or copy `~/.mmx/config.json`, never call `mmx auth login/logout/refresh`.

**Workers.** `agy` / `gemini-4-hydrogen-medium` (the user's agy account has only hydrogen; codex is out of quota). Review: one `review_only` Run by `claude` / `claude-sonnet-5-5` (`medium`). Gemini commits end with the co-author line in AGENTS.md rule 6.

**Allowed paths.** `crates/polyclave-adapters/src/minimax.rs` (new), `crates/polyclave-adapters/src/lib.rs` (the `mod` line and a re-export only), `crates/polyclave-adapters/tests/mmx_text.rs` (new), `crates/polyclave-adapters/tests/fixtures/mmx/` (new), `HANDOFF.md`. No new dependencies.

## Task 1 · `mmx` text runner with fake-CLI tests

Commit: `feat(adapters): run a single mmx text request with an explicit model and a checked receipt`

- `minimax::run_text(req) -> Result<MmxReply, MmxError>`: spawns the `mmx` binary given by path (no `PATH` lookup inside the function), writes the messages JSON to stdin, enforces the host timeout, and supports cancellation that kills the whole process group and reaps it.
- `MmxReply` holds the text, the requested model, the model the response names, stop reason and usage, as `mmx` reports them.
- Errors are distinct: `Auth` (exit 3), `Quota` (exit 4; the message says a 429 may be a rate limit or an exhausted plan), `Timeout`, `Cancelled`, `Network`, `Usage`, `BadOutput` (non-JSON or missing fields), `ModelMismatch` (response model differs from the requested one), `Truncated` (stop reason says max tokens), `ToolRequest` (the reply asks for a tool; no tools are authorized). The last three must be errors even when `mmx` exits 0.
- Never log the request or reply body at info level; never print credentials.

Tests (`tests/mmx_text.rs`), through the real spawn path: the fake is a `/bin/sh` wrapper in `tests/fixtures/mmx/` that `exec`s a differently named script and leaves a long-lived helper child, as AGENTS.md delivery rule 2 requires. Cover: normal reply; model mismatch; truncated; tool request; non-JSON; exit 3; exit 4; host timeout; cancel (assert the helper child is gone). Timing comes from barriers or process exit, never sleeps.

## Task 2 · Host-only real acceptance and receipt record

Commit: `test(adapters): add an opt-in real mmx acceptance check`

- One `#[ignore]` test that runs only with `POLYCLAVE_REAL_MMX=1`: calls `run_text` against the real `mmx` with `MiniMax-M4`, `--max-tokens` 16, asking for the single word `ok`, and asserts a reply with no error. It prints the requested and returned model and the usage.
- Workers do not run it. The merge reviewer runs it once on the host and records the printed receipt in `HANDOFF.md` and the D31 entry table.

## Done

Workspace checks from AGENTS.md (fmt, Clippy with `-D warnings`, workspace tests) and the privacy scan pass. The report goes to `HANDOFF.md`; the ready line names the branch or Run result branches and SHAs.
