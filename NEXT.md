# Next job: P0 batch 2 — host-derived risk, blocked Workers, ticket budgets, weekly Evolution, CUA removal

P0 batch 1 (honest completion, non-blocking startup, strict cross-vendor review, review-off semantics) is merged at `b7b25f2`; see the last section of `HANDOFF.md`.

Work list: `docs/superpowers/plans/2026-11-30-polyclave-v5-p0-batch2.md` (6 Tasks). Workers: Polyclave Runs (`codex` / `gpt-6.1-terra` / `medium`); reviewer: `claude` / `claude-sonnet-5-5` / `medium`. Tasks 1-5 start from `main`; Task 6 stacks on Task 5.

P0 batch 3 (next): remove the 24 KB review diff cap in favour of chunked or full-worktree review with a host-verified file-coverage receipt (`ReviewMode::Off` never blocked by size); single-account GitHub / local-branch PR Gate mode with the dual-account preflight kept as an optional `strict` policy; default gate entry after `done`; live-verify the Claude Worker `Bash` tool inside Seatbelt.
