# Batch 6A Task A — independent Round-5 review

## Verdict

**REVISE** — High: 0, Medium: 1, Low: 0, Nits: 0.

## Round-4 finding

Commit `7613e2b` rejects `%` in both the batch script path and every argument before starting the child. It closes the specific `%VAR%` expansion reported in Round 4; it also rejects embedded double quotes, CR, LF and NUL. The new Windows test covers spaces and rejection of percent-containing script and argument paths. It does not exercise quote rejection or alternative cmd expansion settings. Native Windows execution was not available for this review.

## Medium

1. **Batch launch still allows delayed expansion to alter paths** — `crates/polyclave-os/src/windows.rs:90-117`, `crates/polyclave-adapters/src/acp.rs:1002-1015`. The launcher uses `/d /s /c` but does not pass `/v:off`, and validation accepts `!`. Windows can enable delayed expansion for cmd processes through the machine or user `Command Processor\DelayedExpansion` registry setting; `/d` only disables AutoRun. In that configuration, an accepted script or `--gemini-dir`/`--add-dir` path containing `!TEMP!` can be expanded, and unmatched `!` can be removed, even inside quotes. This can select a different directory or prevent startup, with the same isolation implications as the Round-4 issue. This is a static inference from the command line and cmd semantics, not a native reproduction. Explicitly disable delayed expansion with `/v:off` (or reject `!` fail-closed), and add a native Windows regression that enables delayed expansion for the launched cmd and checks literal script and argument paths, including unmatched `!`. Microsoft documents [`/v:off` and `/d`](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd); cmd's own help describes the registry default.

## Other review areas

No additional High or Medium finding was identified in the reviewed ACP permission policies, token handling, process-tree cleanup, suspended Windows Job Object startup, or Hub and PR Gate reviewer wiring. Host-only authorization is deliberately fail-closed for ambiguous permission payloads; compatibility with real agy remains a live-check item.

## Verification

- Reviewed `ea0dda8..7613e2b`, prior review findings, and the final Windows patch. `git diff --check ea0dda8..7613e2b` passed.
- `cargo test --locked -p polyclave-adapters --test acp_bridge` passed on macOS: 20 tests. These use fake agents; they do not verify live agy behavior or native Windows parsing and Job Objects.
- Native Windows tests, CI status, full workspace gates and real agy integration were not verified in this review.
