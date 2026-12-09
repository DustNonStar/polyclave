# Pre-Batch-9 audit agenda

- **Owner:** the user runs the full project audit (roadmap row 9 entry condition), and the merge reviewer prepares this list.
- **Written:** 2026-12-08, from the gate-cleanup job.

## Why this list exists

The project's goal is for the lead and its AIs to run development without the user's constant attention. During gate-cleanup, the merge reviewer had to step in about 18 times in roughly 45 minutes. Only 3 of those touchpoints were real user decisions: the Worker model, the codex service tier and its cut-off date. Every other touchpoint shows a gap that a finished product must close; otherwise the user would have to relay messages just as the reviewer does today.

## A. The lead lacks a tool or a right

1. **Full tests.** Job-branch host checks run a reduced sandboxed set. `cargo test` and `npm run test:browser` are recorded as "left to the host gate and CI", but nothing runs them automatically. The host should run the full suite itself, outside the Worker sandbox or in a profile that allows loopback, and record the result in the gate.
2. **GitHub for job branches.** Job-branch gates are local-only: there is no push, no CI trigger and no reading of CI results. Today the reviewer pushes and watches CI by hand.
3. **Dispatch bases.** `dispatch_task` needs a local `base_branch`. A head that exists only on GitHub or in the mirror cannot be dispatched on. Commits staged by a `needs_review` Run are not reachable by the next Worker, so partial work is lost. When the base branch was missing, the host refused with only "Tool request refused" instead of a clear reason such as "base_branch not found locally".
4. **Ticket budgets.** The lead cannot extend a Ticket, so gate-cleanup needed three follow-up Tickets, each approved by hand. Options:
   - a per-job total cap set by the user, inside which the lead extends;
   - automatic renewal up to that cap.
5. **Merge and cleanup.** Merging into main, the HANDOFF verdict and branch deletion all depend on the merge reviewer. The target is one user click at `awaiting_human_approval`, or a policy-based auto-merge, with the verdict written by the host.
6. **Resolving Runs.** Resolving superseded or accepted Runs is manual. The host could resolve a Run as superseded when a later Run on the same Ticket and task lands.

## B. Rules that stop Workers too often

**Status:** items 8, 9, 10 and 10a are adopted (user, 2026-12-08). See AGENTS.md rules 4, 7 and 10, and the fixed instruction block in `scripts/lead/README.md`. The audit only checks how they worked.

7. **Detail items.** Detail items go to the merge reviewer (AGENTS.md). Proposal: the lead decides detail items itself, the job's review Run checks each decision, and only `direction` items go to the user.
8. **Existing tests.** "Never change an existing test" stopped codex five times in gate-cleanup, even though the tests were new in the same job and encoded the bug. Proposal: a Worker may change a test when the commit body names the test and gives the reason, and the review Run checks that no test was weakened.
9. **When to stop.** Worker instructions should say: stop only when an existing assertion conflicts with the rule and no permission covers it; for any other ambiguity, take the safer reading, note it in the report and continue. One stop came from "no fetch/push" being read as applying to test fixtures.
10. **"Complete" in reports.** Workers mark Runs incomplete when only host checks and the review remain. Define complete as: the code and the in-sandbox checks are done. The host checks belong to the host.

10a. **One fixed instruction block (lead, 2026-12-08).** The lead's own wording cost Runs in gate-cleanup:
   - wrong `VERDICT:` words in `rd0114b4d`, so `valid_review` came back false;
   - a Ticket mandate worded more loosely than the cherry rule;
   - "no fetch/push" read as applying to test fixtures;
   - two test-change permissions that were too narrow.

   Proposal: a fixed block in `scripts/lead/README.md` that carries the stop rule (9), the definition of complete (10), the `VERDICT` format and the test-change rule (8). The lead copies it unchanged into every Worker and review Run.

## C. Relay and timing

11. **Crossing messages.** Messages crossed three times between the lead and the reviewer, and one Run was spent on a superseded instruction. Removing the human relay (A and B) removes most of this. Until then, the lead could let a dispatch wait briefly for a reply to an open question.

## D. Carried-over technical items

12. Per-Run gates still push before review. Job-branch gates review first.
13. Redesign of `detect_sandbox_denial`.
13a. **UI checks inside Worker sandboxes.** Workers of every vendor have no `node_modules` in the sandbox, so they cannot run `tsc`, `npm run build` or `test:browser`. In 8.2 every UI job lost a CI or fix round to a type error or browser failure that only the host or CI found (job A: `client_kind`; job B B1: `noUncheckedIndexedAccess` in `chat.ts`). Options: a read-only `node_modules` mount or offline package cache in the sandbox, or a host-side `tsc` step before a Run reports done.
14. Move the sandbox probe from `polyclave-store` to `polyclave-os`. This needs a store→os dependency and moving the tests.
15. Ticket design:
    - one Ticket per user message;
    - the cap of 9 is tight.
16. gate-cleanup review findings that were not fixed in the job:
    - the mirror preflight runs up to three times;
    - `git cherry` ignores merge commits;
    - the one-time cleanup is never retried after errors.

    Fix Run `r497193ba` is expected to close the retry finding and only add comments for the other two.

## E. Retiring the merge reviewer (user question, 2026-12-08)

Spec decision 43 keeps a merge reviewer (Claude) as the final check: diff, CI, and a browser check at 1440 and 375. Decision 18 defines merge modes per repository (`human`, `direct`, `by_risk`) and safety floors. Decision 43 also says: never auto-merge until the pipeline is stable, and only after the user explicitly switches. Three things are recorded but not designed:

17. **Undesigned A items.** A design is still missing for items 1 (full suite on the host), 3 (dispatch bases) and 4 (budget rules).
18. **The UI browser check without the merge reviewer.** Options: a Reviewer Run takes screenshots at 1440 and 375 and attaches them to the gate, or the user looks at them when approving.
19. **A "stable pipeline" criterion.** Define when a repository may switch from `human` to `by_risk` or `direct`, for example N consecutive merged jobs with no post-merge fix and no reviewer-missed defect. Also define what switches it back.

## F. Model roster (user decision, 2026-12-08)

20. **Add MiniMax M4 after the current work.** Once this part of the work is done, add MiniMax M4 through its API. It is the intended manager in place of DeepSeek V4.1 Flash, because of its higher Artificial Analysis intelligence index (47 against 32, both at max effort). Before giving it a role, run the eval in `docs/superpowers/evals/2026-12-08-c1-cleanup-bug.md`. Spec decisions 27 and 39 (manager roster and floors) change when the MiniMax job is planned.
21. **Keep DeepSeek.** It stays as a heterogeneous analysis model. Its API is cheap, and cheaper still outside Chinese working hours, which is daytime for the user, so quota is not a concern.
22. **Reuse persistent per-vendor manager sessions for read-only reviews and multi-slice audits (Batch 9 design input, 2026-12-09).** Today every `review_only` or audit Run spawns a fresh one-shot Worker session (`POST /api/runs`), losing prompt cache and re-reading project context on every slice. In Batch 9, route read-only reviews, multi-slice audits, and advisory consultations to persistent per-vendor `manager` sessions backed by `hub_provider_threads` (`--resume` incremental delta to maximize prompt cache hits and cut quota spend, paired with Batch 9 compaction/notebook), while keeping code-writing Workers strictly per-Attempt isolated.
