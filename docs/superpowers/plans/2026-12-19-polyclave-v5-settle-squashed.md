# settle-squashed · Verify an exact squash of a linear Worker chain

The mcode-reviewer-tools job combined three commits from two delivered Runs into dc2d882, followed by report 5fc2e19. The original intermediate blobs could not be published. The main tree at the squash matched the final result, yet per-commit cherry verification refused settlement. See the verdict in docs/handoff/a-class-followups-2026-12-17.md. Use synthetic fixtures only. Leave historical cancelled tickets alone.

## Dispatch

From the current main, one new Ticket with four Runs (two successive Workers, one independent review, one reserved fix). Task 2 starts from Task 1's result. Both Workers use agy / gemini-helium-high / high. Review uses dsh / deepseek-official/deepseek-flash / max, review_only, on the entire range. Record each choice. No substitutions. Report any quota or model mismatch. Branch lead/settle-squashed built by the merge reviewer from the final Run result. Early check after Task 1, keep going. Post final SHA, base, Run IDs, evidence, review findings and HANDOFF report. No push, merge, real service changes or real vendor launches by the Runs. Never call RunPod or GitHub MCP tools in any test, probe or check. No credential changes. No new dependency. Use the AGENTS.md Gemini trailer and explicit staging. No literal personal paths or credentials in fixtures.

## Task 1 · Persist an explicit verification method

Commit: `feat(store): preserve squash-equivalent lead settlement evidence`

Allowed paths: crates/polyclave-store/src/hub.rs and crates/polyclave-store/tests/store.rs.

Extend the existing verified_by contract with squash_equivalent. Upgrade the old SQLite CHECK constraint transactionally, including databases predating verified_by. Preserve all existing records, keys, constraints, cascading deletes and prior JSON defaults. No new persistent table. Keep the writer's complete candidate check, invalid method rejection, replay idempotence and conflicting-evidence rejection. Store only records verification supplied by the trusted settlement path. Test through Store::open against both older schemas, fresh writes, reopen and replay. Include the project deletion classification check all_project_tables_are_classified_and_deleted. Do not weaken tests.

## Task 2 · Verify one exact squash through the real route

Commit: `fix(daemon): settle an exact same-base squash of chained Worker results`

Allowed paths: bins/polyclaved/src/hub_api.rs, bins/polyclaved/src/hub_api/job_branch_tests.rs, optional bins/polyclaved/src/hub_api/squash.rs.

Keep existing ancestor and patch-equivalence paths and their errors. Only on a genuine missing patch may the whole ticket try this additional proof. Never treat a Git error, bad input, malformed output or an empty range as proof. Reuse run_clean_git, fixed validated commit IDs, no checkout, ref changes, hooks, user config or writes to the source repo.

- Use all delivered coding candidates for this ticket. Order by exact base/result linkage, independent of timestamps. Require one unambiguous linear chain from a valid base, no missing or duplicate links, forks, cycles, merges or empty Run deltas. Each base must be an ancestor of its result. Include multiple commits within a Run. The combined range must include at least two commits and a nonempty net change.
- The caller supplies the exact squash commit as merged_sha, which must remain reachable from local main. Require exactly one parent equal to the first base and the entire tree OID equal to the final result tree. A later report on main is fine. Pass the squash SHA itself for this proof, not the later report SHA. No heuristic search, path subsets, approximate matching, rebased squash or mixed partial coverage. Older individually proven settlement paths remain available.
- Persist all original Run identities and result SHAs together with the verified squash SHA and the new method in one existing settlement transaction. No partial records or automatic close. Preserve ticket ownership, unresolved Run and manual acceptance rules.
- Exercise POST /tickets/{id}/settle-lead-merge on temporary real git repos. Demonstrate the previous refusal then success for two chained Runs spanning three commits and a later report on main. Verify evidence after reopen, idempotent repeat and normal close done. Cover a multi-commit single Run. Refuse partial or extra content, a different parent even with identical final tree, a side branch outside main, broken chains and zero net change. Assert no partial settlement. Keep ancestor, rebase, pending and invalid-base tests green.

## Independent review and gate

Review migration/rollback and replay, Git proof and caller, false positives, no weakened tests. Run relevant Store and daemon tests against the final candidate, report commands, counts and sandbox-only gaps separately. Workers run focused checks and formatting during development. The merge reviewer runs locked workspace fmt, Clippy all-targets with warnings denied, workspace tests, privacy scan before push and exact-head macOS and Windows CI. No timing sleeps, no CI polling. After merge verify main CI and settle the new job normally. This work does not authorize stopping a pre-existing daemon.
