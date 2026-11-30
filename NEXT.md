# Next job: P0 batch 3 — chunked review, single-account and local PR Gate, default gate entry

The work list is `docs/superpowers/plans/2026-11-30-polyclave-v5-p0-batch3.md`. P0 batch 2 is merged at `a50bc79`; see the last sections of `HANDOFF.md`.

1. Task 1: review a large range in chunks, with a host-verified file-coverage receipt. This removes the 24 KB cap. `ReviewMode::Off` is never blocked by size.
2. Task 2: single-account GitHub becomes the default policy. The dual-account flow with branch protection becomes the optional `strict` policy.
3. Task 3: a local-only PR Gate for repositories without a GitHub remote.
4. Task 4: default gate entry when a Run is `done`. This adds a defaults route, a derived `repo_slug`, a Hub notice, an opt-in `auto_gate_on_done` policy and a pre-filled dialog.
5. Task 5: the lead checks, live on the host, the Claude Worker `Bash` tool inside Seatbelt.

Dispatch order:
- Tasks 1 and 2 run in parallel from `main`.
- Task 3 starts from the merged Tasks 1 and 2.
- Task 4 starts from Task 3.
- Task 5 runs after Task 4 is merged.

Workers: Polyclave Runs (`codex` / `gpt-6.1-terra` / `medium`). Reviewer: `claude` / `claude-sonnet-5-5` / `medium`.
