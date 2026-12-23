# Worker

- Compare the ticket with the actual branch, baseline and paths. Check both sides of renames. A missing prerequisite is an evidence gap. [Authorization](../superpowers/specs/v5/17-authorization.md)
- Self-check the changed behavior through its real entry point. State which checks used fixtures, which ran on the host and which need a different platform. [Verification](../superpowers/specs/v5/24-verification.md)
- Keep the current Attempt isolated. Preserve recoverable work on cancellation or failure. A terminal status cannot prove that every commit was delivered. [Cleanup case](../superpowers/evals/2026-12-08-c1-cleanup-bug.md)
- Record progress, test results and open questions. Submit the required receipt once for the exact candidate. Leave approval and merge to the authorized roles. [Handoff](../superpowers/specs/v5/20-handoff.md)
- Run the repository's completeness tests (for example every store table classified for project deletion) and clippy with `--all-targets` for touched crates; give test-only helpers their callers' `cfg`. [Lessons 53, 54](../LESSONS.md)
- Use only `@example.invalid` / `@example.com` in test fixtures and allowlisted `Co-authored-by` trailers so the cumulative `privacy-scan` passes on every commit; audit `#[cfg(unix)]`/`#[cfg(windows)]` imports and lints (such as `permissions_set_readonly_false`) before committing. [Lessons 54, 61, 62](../LESSONS.md)
- Never hardcode SQLite auto-increment IDs or reuse shared fixture session IDs in new tests (use `last_insert_rowid()` and dedicated IDs), and never manually simulate missing production wiring inside acceptance tests. [Lessons 64, 66](../LESSONS.md)
