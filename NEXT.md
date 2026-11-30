# Next job: P0 batch 4 — protected-branch mode per repository

The work list is `docs/superpowers/plans/2026-11-30-polyclave-v5-p0-batch4.md`. It implements user decision 16 in `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`. P0 batch 3 is closed; see the last section of `HANDOFF.md`.

1. Task 1: store a protected-branch mode per repository (second account or designated merger), with one function for the effective policy.
2. Task 2: the single-account preflight detects a branch that requires an approving review and refuses before any push.
3. Task 3: designated-merger mode (Parts 3a and 3b). Polyclave opens the PR and requests the merger's review; after the person's approval it waits for the merger to merge on GitHub, and never merges itself.
4. Task 4: apply GitHub branch protection only when the person asks and confirms.
5. Task 5: repository merge settings in the UI, and the awaiting-merger gate state.
6. Task 6: batch 3 follow-ups.
7. Task 7: a live check by the lead on the private acceptance sandbox.

The Tasks run in order, each from the previous one's verified branch.

Workers: Polyclave Runs (`codex` / `gpt-6.1-terra` / `medium`). Reviewer: `claude` / `claude-sonnet-5-5` / `medium`.
