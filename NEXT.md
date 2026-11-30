# Next job: P0 batch 3 — PR Gate review coverage and single-account mode

P0 batch 2 (host-derived risk, blocked Workers, ticket budgets, weekly Evolution, CUA removal, review mode on the gate DTO) is merged at `a50bc79`; see the last section of `HANDOFF.md`.

P0 batch 3 (work list to be written):
1. Remove the 24 KB review diff cap (`MAX_REVIEW_DIFF_BYTES`, `crates/polyclave-hub/src/pr_gate.rs:32`): exclude lockfiles and generated noise, review in chunks or in a disposable read-only worktree, and require a host-verified file-coverage receipt; `ReviewMode::Off` is never blocked by size.
2. Single-account GitHub / local-branch PR Gate mode: cross-vendor review still runs locally, review output is posted as a PR `COMMENT`, the merge uses the single token locked to `expectedHeadOid` on human approval; the dual-account + branch-protection preflight (`crates/polyclave-hub/src/scm.rs`) becomes an optional `strict` policy.
3. Default gate entry after a Run is `done`.
4. Live-verify the Claude Worker `Bash` tool inside macOS Seatbelt.

Workers: Polyclave Runs (`codex` / `gpt-6.1-terra` / `medium`); reviewer: `claude` / `claude-sonnet-5-5` / `medium`.
